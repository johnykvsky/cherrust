//! Questions, file choosers, node properties, the trash and the jump window.

use super::App;
use super::files::Pick;
use super::save::Then;
use cherrust::core::doc::{Kind, Props};
use cherrust::core::search;
use eframe::egui::{
    Align, Button, ComboBox, Context, Grid, Id, Key, Layout, Modal, Popup, ScrollArea, TextEdit,
    TextStyle, Ui, vec2,
};
use std::path::PathBuf;

/// What a button of a question does.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Nothing,
    Finish(Then),
    Discard(Then),
    Save(Then),
    SaveAs { leaving: bool, then: Then },
    Overwrite { leaving: bool, then: Then },
    Reload,
    Restore,
    DiscardFound,
    OfferNext,
    Import(PathBuf),
    Picked(Pick, PathBuf),
    EmptyTrash,
}

pub enum Dialog {
    Question {
        title: String,
        detail: String,
        answers: Vec<(&'static str, Answer)>,
        default: usize,
    },
    Properties {
        title: &'static str,
        /// Some for a new node: true makes it a subnode.
        make: Option<bool>,
        props: Props,
        fresh: bool,
        in_tree: bool,
    },
    Trash {
        selected: usize,
    },
    Jump {
        query: String,
        searched: Option<String>,
        found: Vec<(i64, String)>,
        selected: usize,
    },
}

/// What a dialog leads to. It closes with anything but `Open`.
enum Outcome {
    Open,
    Close,
    Answer(Answer),
    Properties(Option<bool>, Props, bool),
    Restore(i64),
    AskEmpty,
    Jump(i64),
}

pub fn show(app: &mut App, ctx: &Context) {
    if app.picker.is_some() {
        let modal = Modal::new(Id::unique("picker")).show(ctx, |ui| {
            ui.label("Choose a file in the other window.");
            ui.button("Cancel").clicked()
        });
        if modal.inner {
            app.picker = None;
        }
        return;
    }
    let Some(mut dialog) = app.dialogs.pop_front() else {
        // One more frame, for `take_focus`.
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            ctx.request_repaint();
        }
        return;
    };
    let mut outcome = Modal::new(Id::unique("dialog"))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            match &mut dialog {
                Dialog::Question {
                    title,
                    detail,
                    answers,
                    default,
                } => question(ui, title, detail, answers, *default),
                Dialog::Properties {
                    title,
                    make,
                    props,
                    fresh,
                    in_tree,
                } => properties(ui, title, *make, props, fresh, *in_tree),
                Dialog::Trash { selected } => trash(ui, app, selected),
                Dialog::Jump {
                    query,
                    searched,
                    found,
                    selected,
                } => jump(ui, app, query, searched, found, selected),
            }
        })
        .inner;
    if matches!(outcome, Outcome::Open) && pressed(ctx, Key::Escape) {
        outcome = match &dialog {
            Dialog::Question { answers, .. } => Outcome::Answer(answers[0].1.clone()),
            _ => Outcome::Close,
        };
    }
    if matches!(outcome, Outcome::Open) {
        return app.dialogs.push_front(dialog);
    }
    if app.dialogs.is_empty() {
        // Back to where it was.
        match dialog {
            Dialog::Properties { in_tree: true, .. } => {
                app.tree.focus = true;
                app.editor.focus = false;
            }
            _ => app.editor.focus = true,
        }
    }
    ctx.request_repaint();
    match outcome {
        Outcome::Open | Outcome::Close => {}
        Outcome::Answer(answer) => app.answer(answer),
        Outcome::Properties(make, props, in_tree) => app.set_properties(make, props, in_tree),
        Outcome::Restore(id) => app.edit_tree(|doc| {
            doc.restore(id);
            Ok(Some(id))
        }),
        Outcome::AskEmpty => app.dialogs.push_back(Dialog::Question {
            title: "Empty the trash?".into(),
            detail: "The deleted nodes cannot be brought back, except from a backup.".into(),
            answers: vec![("Cancel", Answer::Nothing), ("Empty", Answer::EmptyTrash)],
            default: 0,
        }),
        Outcome::Jump(node) => app.select(node),
    }
}

fn pressed(ctx: &Context, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(Default::default(), key))
}

fn question(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    answers: &[(&'static str, Answer)],
    default: usize,
) -> Outcome {
    ui.set_max_width(420.0);
    ui.heading(title);
    ui.label(detail);
    ui.add_space(4.0);
    let mut chosen = None;
    let mut focused = false;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        for (i, (label, _)) in answers.iter().enumerate().rev() {
            let button = ui.add(Button::new(*label).selected(i == default));
            focused |= button.has_focus();
            if button.clicked() {
                chosen = Some(i);
            }
        }
    });
    // Enter on a button that was reached with Tab presses that one.
    if !focused && pressed(ui.ctx(), Key::Enter) {
        chosen = Some(default);
    }
    match chosen {
        Some(i) => Outcome::Answer(answers[i].1.clone()),
        None => Outcome::Open,
    }
}

fn properties(
    ui: &mut Ui,
    title: &str,
    make: Option<bool>,
    props: &mut Props,
    fresh: &mut bool,
    in_tree: bool,
) -> Outcome {
    ui.set_max_width(360.0);
    ui.heading(title);
    // Enter in an entry is OK; elsewhere it is for the focused widget.
    let mut elsewhere = false;
    let mut name_id = Id::NULL;
    Grid::new("properties").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        let name = ui.add(TextEdit::singleline(&mut props.name).desired_width(280.0));
        if std::mem::take(fresh) {
            name.request_focus();
        }
        name_id = name.id;
        ui.end_row();
        ui.label("Type");
        let kinds = ComboBox::from_id_salt("kind")
            .selected_text(props.kind.as_str())
            .show_ui(ui, |ui| {
                for kind in Kind::ALL {
                    ui.selectable_value(&mut props.kind, kind, kind.as_str());
                }
            });
        elsewhere |= kinds.response.has_focus() || Popup::is_any_open(ui.ctx());
        ui.end_row();
        ui.label("Tags");
        ui.add(TextEdit::singleline(&mut props.tags).desired_width(280.0));
        ui.end_row();
        ui.label("");
        let read_only = ui.checkbox(&mut props.read_only, "Read only");
        elsewhere |= read_only.has_focus();
        ui.end_row();
    });
    let (mut ok, mut cancel) = (false, false);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let button = ui.add(Button::new("OK").selected(true));
        ok = button.clicked();
        elsewhere |= button.has_focus();
        let button = ui.button("Cancel");
        cancel = button.clicked();
        elsewhere |= button.has_focus();
    });
    ok |= !elsewhere && pressed(ui.ctx(), Key::Enter);
    if cancel {
        return Outcome::Close;
    }
    if ok && props.name.trim().is_empty() {
        ui.memory_mut(|m| m.request_focus(name_id));
        ok = false;
    }
    if !ok {
        return Outcome::Open;
    }
    let mut props = props.clone();
    props.name = props.name.trim().to_string();
    Outcome::Properties(make, props, in_tree)
}

/// A list with one selected row. Returns a double clicked row.
fn list(ui: &mut Ui, lines: &[&str], selected: &mut usize) -> Option<usize> {
    let last = lines.len().checked_sub(1)?;
    let before = *selected;
    if pressed(ui.ctx(), Key::ArrowDown) {
        *selected += 1;
    }
    if pressed(ui.ctx(), Key::ArrowUp) {
        *selected = selected.saturating_sub(1);
    }
    *selected = (*selected).min(last);
    let height = ui.text_style_height(&TextStyle::Body) + 6.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = ScrollArea::vertical().max_height(320.0).auto_shrink(false);
    if *selected != before {
        area = area.vertical_scroll_offset((*selected as f32 * height - 160.0).max(0.0));
    }
    let mut chosen = None;
    area.show_rows(ui, height, lines.len(), |ui, range| {
        for i in range {
            let row = Button::selectable(i == *selected, lines[i])
                .truncate()
                .right_text("");
            let row = ui.add_sized(vec2(ui.available_width(), height), row);
            if row.clicked() {
                *selected = i;
            }
            if row.double_clicked() {
                chosen = Some(i);
            }
        }
    });
    chosen
}

fn trash(ui: &mut Ui, app: &App, selected: &mut usize) -> Outcome {
    let Some(doc) = app.doc.as_ref() else {
        return Outcome::Close;
    };
    ui.set_width(480.0);
    ui.heading("Trash");
    let entries: Vec<(i64, String)> = doc
        .trash()
        .into_iter()
        .map(|(id, when)| (id, format!("{}   {}", local_time(when), doc.breadcrumb(id))))
        .collect();
    let lines: Vec<&str> = entries.iter().map(|(_, l)| l.as_str()).collect();
    if lines.is_empty() {
        ui.label("The trash is empty.");
    }
    let mut chosen = list(ui, &lines, selected);
    let mut focused = false;
    let mut outcome = Outcome::Open;
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.add_enabled_ui(!entries.is_empty(), |ui| {
            let button = ui.button("Restore");
            focused |= button.has_focus();
            if button.clicked() {
                chosen = Some(*selected);
            }
            let button = ui.button("Empty trash…");
            focused |= button.has_focus();
            if button.clicked() {
                outcome = Outcome::AskEmpty;
            }
        });
        let button = ui.button("Close");
        focused |= button.has_focus();
        if button.clicked() {
            outcome = Outcome::Close;
        }
    });
    if !focused && pressed(ui.ctx(), Key::Enter) {
        chosen = Some(*selected);
    }
    match chosen.and_then(|i| entries.get(i)) {
        Some(&(id, _)) => Outcome::Restore(id),
        None => outcome,
    }
}

fn jump(
    ui: &mut Ui,
    app: &App,
    query: &mut String,
    searched: &mut Option<String>,
    found: &mut Vec<(i64, String)>,
    selected: &mut usize,
) -> Outcome {
    let Some(doc) = app.doc.as_ref() else {
        return Outcome::Close;
    };
    ui.set_width(480.0);
    let enter = pressed(ui.ctx(), Key::Enter);
    // Before the entry, which would take the arrows.
    let mut steps = 0;
    if pressed(ui.ctx(), Key::ArrowDown) {
        steps = 1;
    } else if pressed(ui.ctx(), Key::ArrowUp) {
        steps = -1;
    }
    let entry = ui.add(
        TextEdit::singleline(query)
            .hint_text("Node name or tag")
            .desired_width(f32::INFINITY),
    );
    entry.request_focus();
    if searched.as_ref() != Some(query) {
        *found = search::names(doc, query, 200)
            .into_iter()
            .map(|id| (id, doc.breadcrumb(id)))
            .collect();
        *searched = Some(query.clone());
        *selected = 0;
    }
    if steps != 0 {
        *selected = selected
            .saturating_add_signed(steps)
            .min(found.len().saturating_sub(1));
    }
    let lines: Vec<&str> = found.iter().map(|(_, l)| l.as_str()).collect();
    let chosen = list(ui, &lines, selected).or(enter.then_some(*selected));
    match chosen.and_then(|i| found.get(i)) {
        Some(&(id, _)) => Outcome::Jump(id),
        None => Outcome::Open,
    }
}

fn local_time(when: i64) -> String {
    let when: libc::time_t = when;
    // SAFETY: both pointers are valid, and all zeros is a valid `tm`.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&when, &mut t).is_null() {
            return String::new();
        }
        t
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min
    )
}
