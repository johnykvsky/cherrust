//! The node tree. Only the visible rows are drawn.

use super::App;
use super::theme;
use cherrust::core::config::{Settings, TreeIcons};
use cherrust::core::doc::{Doc, Kind, ROOT};
use eframe::egui::{
    Align2, EventFilter, Id, Key, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use std::collections::HashSet;

#[derive(Default)]
pub struct Tree {
    /// Includes nodes hidden in collapsed branches.
    pub expanded: HashSet<i64>,
    /// Visible nodes with their depth.
    rows: Vec<(i64, usize)>,
    pub focus: bool,
    /// Scroll to this node in the next frame.
    reveal: Option<i64>,
}

pub fn id() -> Id {
    Id::unique("tree")
}

impl Tree {
    /// Lists the visible rows again, after the tree or `expanded` changed.
    pub fn rebuild(&mut self, doc: Option<&Doc>) {
        self.rows.clear();
        let Some(doc) = doc else { return };
        let mut stack: Vec<_> = doc.children(ROOT).iter().rev().map(|&n| (n, 0)).collect();
        while let Some((node, depth)) = stack.pop() {
            self.rows.push((node, depth));
            if self.expanded.contains(&node) {
                stack.extend(doc.children(node).iter().rev().map(|&n| (n, depth + 1)));
            }
        }
    }

    /// Makes a node visible.
    pub fn reveal(&mut self, doc: &Doc, node: i64) {
        let mut up = doc.parent(node);
        while up != ROOT {
            self.expanded.insert(up);
            up = doc.parent(up);
        }
        self.rebuild(Some(doc));
        self.reveal = Some(node);
    }

    fn index(&self, node: Option<i64>) -> Option<usize> {
        self.rows.iter().position(|&(n, _)| Some(n) == node)
    }
}

enum Act {
    Select(i64),
    Toggle(i64),
    Edit,
    Run(&'static str),
    /// Moved node, node under it, and where in the row it was dropped.
    Drop(i64, i64, f32),
}

const MENU: &[&[(&str, &str)]] = &[
    &[("Rename / Properties…", "node-properties")],
    &[
        ("Add Node…", "add-node"),
        ("Add Subnode…", "add-subnode"),
        ("Duplicate Node", "duplicate-node"),
        ("Delete Node", "delete-node"),
    ],
    &[
        ("Export Node…", "export-node"),
        ("Export with Subnodes…", "export-subtree"),
    ],
];

fn icon(doc: &Doc, node: i64, style: TreeIcons) -> &'static str {
    match style {
        TreeIcons::Stars if doc.children(node).is_empty() => "☆",
        TreeIcons::Stars => "★",
        TreeIcons::Type => match doc.get(node).map(|p| p.kind).unwrap_or_default() {
            Kind::Text => "≡",
            Kind::Markdown => "M",
            Kind::Json => "{}",
        },
        TreeIcons::None => "",
    }
}

pub fn row_height(ui: &Ui, s: &Settings) -> f32 {
    let font = theme::tree_font(s);
    ui.fonts_mut(|f| f.row_height(&font)).ceil() + 2.0 * s.tree_row_spacing.min(30) as f32
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let mut acts = Vec::new();
    keys(app, ui, &mut acts);
    let c = app.colors;
    let s = &app.config.settings;
    let font = theme::tree_font(s);
    let height = row_height(ui, s);
    let selected = app.editor.node();
    let focused = ui.memory(|m| m.has_focus(id()));
    ui.spacing_mut().item_spacing.y = 0.0;

    let mut area = ScrollArea::vertical().auto_shrink(false);
    if let Some(i) = app.tree.reveal.take().and_then(|n| app.tree.index(Some(n))) {
        // Only when it is out of view.
        let view = ui.available_height();
        let at = i as f32 * height;
        let last = app.tree_scroll;
        if at < last || at + height > last + view {
            area = area.vertical_scroll_offset((at - view / 2.0).max(0.0));
        }
    }
    let Some(doc) = app.doc.as_ref() else { return };
    let rows = &app.tree.rows;
    let output = area.show_rows(ui, height, rows.len(), |ui, range| {
        for &(node, depth) in &rows[range] {
            let size = vec2(ui.available_width(), height);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let response = ui.interact(rect, id().with(node), Sense::click_and_drag());
            let painter = ui.painter();
            let color = if Some(node) == selected {
                painter.rect_filled(rect, 0.0, c.selection_bg);
                if focused {
                    let line = Stroke::new(1.0, c.selection_fg.gamma_multiply(0.6));
                    painter.rect_stroke(rect, 0.0, line, StrokeKind::Inside);
                }
                c.selection_fg
            } else {
                if response.hovered() {
                    painter.rect_filled(rect, 0.0, c.tree_fg.gamma_multiply(0.06));
                }
                c.tree_fg
            };

            let x = rect.left() + 6.0 + depth as f32 * 16.0;
            let y = rect.center().y;
            let arrow = Rect::from_center_size(pos2(x + 7.0, y), vec2(18.0, height));
            if !doc.children(node).is_empty() {
                let (h, w) = (3.0, 5.0);
                let at = |dx, dy| pos2(x + 7.0 + dx, y + dy);
                let points = if app.tree.expanded.contains(&node) {
                    vec![at(-w, -h), at(w, -h), at(0.0, h)]
                } else {
                    vec![at(-h, -w), at(h, 0.0), at(-h, w)]
                };
                painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
            }
            let mut text_x = x + 20.0;
            if s.tree_icons != TreeIcons::None {
                painter.text(
                    pos2(text_x + 8.0, y),
                    Align2::CENTER_CENTER,
                    icon(doc, node, s.tree_icons),
                    font.clone(),
                    color.gamma_multiply(0.65),
                );
                text_x += 24.0;
            }
            painter.text(
                pos2(text_x, y),
                Align2::LEFT_CENTER,
                doc.name(node),
                font.clone(),
                color,
            );

            let on_arrow = response
                .interact_pointer_pos()
                .is_some_and(|p| arrow.contains(p));
            if response.clicked() || response.secondary_clicked() {
                let toggle = on_arrow && response.clicked() && !doc.children(node).is_empty();
                acts.push(if toggle {
                    Act::Toggle(node)
                } else {
                    Act::Select(node)
                });
            }
            if response.double_clicked() && !on_arrow {
                acts.push(Act::Edit);
            }

            response.dnd_set_drag_payload(node);
            let part = |ui: &Ui| {
                ui.input(|i| i.pointer.interact_pos())
                    .map_or(0.5, |p| (p.y - rect.top()) / height)
            };
            if response
                .dnd_hover_payload::<i64>()
                .is_some_and(|n| *n != node)
            {
                let line = Stroke::new(2.0, c.selection_bg);
                match part(ui) {
                    p if p < 0.25 => painter.hline(rect.x_range(), rect.top(), line),
                    p if p > 0.75 => painter.hline(rect.x_range(), rect.bottom(), line),
                    _ => painter.rect_stroke(rect, 0.0, line, StrokeKind::Inside),
                };
            }
            if let Some(moved) = response.dnd_release_payload::<i64>() {
                acts.push(Act::Drop(*moved, node, part(ui)));
            }

            response.context_menu(|ui| {
                for (i, group) in MENU.iter().enumerate() {
                    if i > 0 {
                        ui.separator();
                    }
                    for &(label, action) in *group {
                        if ui.button(label).clicked() {
                            acts.push(Act::Run(action));
                        }
                    }
                }
            });
        }
    });
    app.tree_scroll = output.state.clamped_offset().y;
    for act in acts {
        run(app, ui, act);
    }
}

fn run(app: &mut App, ui: &Ui, act: Act) {
    match act {
        Act::Select(node) => {
            app.show_node(Some(node));
            app.tree.focus = true;
        }
        Act::Toggle(node) => {
            if !app.tree.expanded.remove(&node) {
                app.tree.expanded.insert(node);
            }
            app.tree.rebuild(app.doc.as_ref());
        }
        Act::Edit => app.editor.focus = true,
        Act::Run(action) => app.run(action),
        Act::Drop(moved, over, part) => {
            // So that the undo key takes back the move.
            app.tree.focus = true;
            if over != moved {
                app.edit_tree(|doc| {
                    let parent = doc.parent(over);
                    let siblings = doc.children(parent);
                    let index = siblings.iter().position(|&n| n == over).unwrap_or(0);
                    // The upper or lower quarter places beside, else inside.
                    if part < 0.25 {
                        doc.move_to(moved, parent, index);
                    } else if part > 0.75 {
                        doc.move_to(moved, parent, index + 1);
                    } else {
                        doc.move_to(moved, over, usize::MAX);
                    }
                    Ok(Some(moved))
                });
            }
        }
    }
    ui.ctx().request_repaint();
}

fn keys(app: &mut App, ui: &mut Ui, acts: &mut Vec<Act>) {
    let id = id();
    ui.interact(ui.max_rect(), id, Sense::focusable_noninteractive());
    if super::take_focus(ui.ctx(), &mut app.tree.focus) {
        ui.memory_mut(|m| m.request_focus(id));
    }
    if !ui.memory(|m| m.has_focus(id)) {
        return;
    }
    // Keep the arrows and Tab from moving the focus.
    let filter = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: false,
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    if app.is_asking() {
        return;
    }
    let rows = &app.tree.rows;
    let Some(last) = rows.len().checked_sub(1) else {
        return;
    };
    let selected = app.editor.node();
    let i = app.tree.index(selected);
    let page = ((ui.available_height() / row_height(ui, &app.config.settings)) as usize).max(2) - 1;
    let pressed = |key| ui.input_mut(|i| i.consume_key(Default::default(), key));
    let at = i.unwrap_or(0);
    let target = if pressed(Key::ArrowDown) {
        Some(i.map_or(0, |i| (i + 1).min(last)))
    } else if pressed(Key::ArrowUp) {
        Some(at.saturating_sub(1))
    } else if pressed(Key::Home) {
        Some(0)
    } else if pressed(Key::End) {
        Some(last)
    } else if pressed(Key::PageDown) {
        Some((at + page).min(last))
    } else if pressed(Key::PageUp) {
        Some(at.saturating_sub(page))
    } else {
        None
    };
    if let Some(target) = target {
        let node = rows[target].0;
        app.tree.reveal = Some(node);
        acts.push(Act::Select(node));
    }
    let (Some(node), Some(doc)) = (selected, app.doc.as_ref()) else {
        return;
    };
    let open = app.tree.expanded.contains(&node) && !doc.children(node).is_empty();
    if pressed(Key::Delete) {
        acts.push(Act::Run("delete-node"));
    } else if pressed(Key::Enter) {
        acts.push(Act::Edit);
    } else if pressed(Key::ArrowRight) {
        if !open && !doc.children(node).is_empty() {
            acts.push(Act::Toggle(node));
        }
    } else if pressed(Key::ArrowLeft) {
        if open {
            acts.push(Act::Toggle(node));
        } else if doc.parent(node) != ROOT {
            app.tree.reveal = Some(doc.parent(node));
            acts.push(Act::Select(doc.parent(node)));
        }
    }
}
