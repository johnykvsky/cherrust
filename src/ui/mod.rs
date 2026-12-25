//! The main window and what it shows.

mod actions;
mod dialogs;
mod edit;
mod editor;
mod files;
mod find;
mod keys;
mod recovery;
mod save;
mod system_theme;
#[cfg(test)]
mod tests;
mod theme;
mod tray;
mod tray_icon;
mod tree;
mod window;

use cherrust::core::cli::{self, Start};
use cherrust::core::config::{self, Config, DocState};
use cherrust::core::doc::{Doc, Error, Kind, Props, ROOT, Recovery};
use dialogs::{Answer, Dialog};
use editor::Editor;
use eframe::egui::{self, Context, Popup, ViewportBuilder, ViewportCommand};
use files::Picker;
use find::Find;
use keys::Combo;
use save::Then;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use theme::Colors;
use tree::Tree;

/// Also the name of the .desktop file, so that desktops find the icon.
const APP_ID: &str = "io.github.cherrust";
const ICON: &[u8] = include_bytes!("../../data/io.github.cherrust.png");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const CHECK_EVERY: Duration = Duration::from_secs(2);
/// The cursor stops blinking after this long without input, as in GTK.
const BLINK_FOR: Duration = Duration::from_secs(10);

pub fn run() -> eframe::Result {
    let file = match cli::parse(std::env::args_os().skip(1)) {
        Ok(Start::Window(file)) => file,
        Ok(Start::Help) => {
            println!("{}", cli::HELP);
            return Ok(());
        }
        Ok(Start::Version) => {
            println!("cherrust {VERSION}");
            return Ok(());
        }
        Err(problem) => {
            eprintln!("cherrust: {problem}\n\n{}", cli::HELP);
            std::process::exit(2);
        }
    };
    let config = Config::load();
    // Read while the window is being made.
    let fonts = theme::load_fonts(&config.settings);
    let state = config::load_state();
    let mut viewport = ViewportBuilder::default()
        .with_title("cherrust")
        .with_app_id(APP_ID)
        .with_inner_size([state.width as f32, state.height as f32])
        .with_maximized(state.maximized);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(ICON) {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        // `check_glyphs` adds it when it is needed.
        system_font_fallback: false,
        ..Default::default()
    };
    if on_wayland() && config.settings.minimize_to_tray && is_set("DISPLAY") {
        use winit::platform::x11::EventLoopBuilderExtX11;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }
    // Wayland cannot bring a hidden window back.
    let can_hide = !on_wayland() || options.event_loop_builder.is_some();
    eframe::run_native(
        "cherrust",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, config, fonts);
            app.can_hide = can_hide;
            app.start(file);
            Ok(Box::new(app))
        }),
    )
}

fn is_set(variable: &str) -> bool {
    std::env::var_os(variable).is_some_and(|v| !v.is_empty())
}

/// Where the window goes, unless told otherwise.
fn on_wayland() -> bool {
    is_set("WAYLAND_DISPLAY") || is_set("WAYLAND_SOCKET")
}

pub struct App {
    pub ctx: Context,
    pub config: Config,
    pub colors: Colors,
    pub doc: Option<Doc>,
    pub tree: Tree,
    pub tree_scroll: f32,
    pub tree_visible: bool,
    pub pane: f32,
    pub editor: Editor,
    pub find: Find,
    pub dialogs: VecDeque<Dialog>,
    pub picker: Option<Picker>,
    pub recent: Vec<PathBuf>,
    /// Changes of an earlier run, while asking what to do with them.
    recovery: Option<Recovery>,
    keys: Vec<(Combo, &'static str)>,
    /// Known since the last `refresh_title`.
    pub dirty: bool,
    title: String,
    pub path_shown: String,
    /// The outside change seen at the last check, and the one the user chose
    /// to ignore.
    seen: Option<(SystemTime, u64)>,
    ignored: Option<(SystemTime, u64)>,
    next_check: Instant,
    /// When to autosave, and when the first unsaved change was made.
    autosave: Option<(Instant, Instant)>,
    autosave_failed: bool,
    recovery_due: Option<Instant>,
    /// The recovery file could not be written when last tried.
    recovery_failed: bool,
    problem: Option<(Instant, Option<&'static str>)>,
    last_input: Instant,
    tree_was_focused: bool,
    closing: bool,
    /// Present only with "minimize_to_tray".
    tray: Option<tray::Tray>,
    can_hide: bool,
    /// The window is hidden, and the tray icon brings it back.
    in_tray: bool,
    /// Present once the theme was "auto". Its thread runs until the app ends.
    system: Option<system_theme::System>,
    /// What "auto" meant when the theme was applied.
    system_dark: bool,
    /// Shortcuts in the settings that make no sense, as last reported.
    bad_shortcuts: Vec<String>,
    /// System fonts are being used for characters that our fonts lack.
    fallback: bool,
    glyphs_checked: u64,
}

impl App {
    pub fn new(ctx: &Context, mut config: Config, fonts: theme::Loading) -> App {
        theme::install_fonts(ctx, fonts, config.settings.tab_width);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let state = config::load_state();
        let theme = config.theme(false);
        let mut app = App {
            ctx: ctx.clone(),
            colors: Colors::new(&theme),
            config,
            doc: None,
            tree: Tree::default(),
            tree_scroll: 0.0,
            tree_visible: state.tree_visible,
            pane: state.pane as f32,
            editor: Editor::default(),
            find: Find::default(),
            dialogs: VecDeque::new(),
            picker: None,
            recent: config::recent(),
            recovery: None,
            keys: Vec::new(),
            dirty: false,
            title: String::new(),
            path_shown: String::new(),
            seen: None,
            ignored: None,
            next_check: Instant::now(),
            autosave: None,
            autosave_failed: false,
            recovery_due: None,
            recovery_failed: false,
            problem: None,
            last_input: Instant::now(),
            tree_was_focused: false,
            closing: false,
            tray: None,
            can_hide: true,
            in_tray: false,
            system: None,
            system_dark: false,
            bad_shortcuts: Vec::new(),
            fallback: false,
            glyphs_checked: u64::MAX,
        };
        app.apply_settings();
        app
    }

    pub fn start(&mut self, file: Option<PathBuf>) {
        let last = config::load_state().last_document.map(PathBuf::from);
        let reopen = self.config.settings.reopen_last_document;
        match file.or_else(|| last.filter(|p| reopen && p.exists())) {
            Some(path) if path.exists() => self.open(&path),
            Some(path) => self.create(&path),
            None => self.refresh_title(),
        }
        self.report_problems();
    }

    fn apply_settings(&mut self) {
        if self.config.settings.theme == "auto" && self.system.is_none() {
            self.system = Some(system_theme::System::follow(&self.ctx));
        }
        self.system_dark = self.is_system_dark();
        let theme = self.config.theme(self.system_dark);
        self.colors = theme::apply(&self.ctx, &theme);
        let (keys, bad) = keys::all(&self.config.settings);
        self.keys = keys;
        if bad != self.bad_shortcuts {
            self.config.problems.extend(bad.iter().cloned());
            self.bad_shortcuts = bad;
        }
        if !self.config.settings.autosave {
            self.autosave = None;
        }
        self.use_tray(self.config.settings.minimize_to_tray);
    }

    /// What the desktop prefers. False if it does not say.
    fn is_system_dark(&self) -> bool {
        let theme = self.system.as_ref().and_then(system_theme::System::theme);
        theme == Some(egui::Theme::Dark)
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut config::Settings)) {
        // Start from the file, so that edits made by hand are not lost.
        let fonts =
            |s: &config::Settings| (s.editor_font.clone(), s.tree_font.clone(), s.tab_width);
        let before = fonts(&self.config.settings);
        self.config = Config::load();
        change(&mut self.config.settings);
        self.config.save();
        if fonts(&self.config.settings) != before {
            let s = &self.config.settings;
            theme::install_fonts(&self.ctx, theme::load_fonts(s), s.tab_width);
        }
        self.apply_settings();
        self.report_problems();
    }

    fn report_problems(&mut self) {
        let problems = std::mem::take(&mut self.config.problems);
        if !problems.is_empty() {
            self.message("Configuration problem, using defaults", problems.join("\n"));
        }
    }

    pub fn message(&mut self, title: &str, detail: impl Into<String>) {
        self.ask(title, detail, vec![("Close", Answer::Nothing)], 0);
    }

    pub fn error(&mut self, title: &str, e: impl std::fmt::Display) {
        self.message(title, e.to_string());
    }

    /// Asks a question. The first answer is for Escape, `default` for Enter.
    fn ask(
        &mut self,
        title: &str,
        detail: impl Into<String>,
        answers: Vec<(&'static str, Answer)>,
        default: usize,
    ) {
        self.dialogs.push_back(Dialog::Question {
            title: title.into(),
            detail: detail.into(),
            answers,
            default,
        });
    }

    /// Something modal is open.
    pub fn is_asking(&self) -> bool {
        !self.dialogs.is_empty() || self.picker.is_some()
    }

    pub fn key_label(&self, action: &str) -> String {
        let key = self.keys.iter().find(|(_, a)| *a == action);
        key.map(|(k, _)| k.label()).unwrap_or_default()
    }

    // ----- documents -----

    fn create(&mut self, path: &Path) {
        match Doc::create(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => {
                self.keep_protected();
                self.error("Cannot create the document", e);
            }
        }
    }

    pub fn open(&mut self, path: &Path) {
        match Doc::open(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => {
                self.keep_protected();
                self.error("Cannot open the document", e);
            }
        }
    }

    /// The document stays open after all: if its changes were given up to
    /// open another one, protect them again.
    fn keep_protected(&mut self) {
        if self.is_dirty() {
            self.schedule_recovery();
        }
    }

    fn note_recent(&mut self, path: &Path) {
        if let Err(e) = config::add_recent(path) {
            eprintln!("cannot store recent documents: {e}");
        }
        self.recent = config::recent();
    }

    fn set_doc(&mut self, doc: Doc) {
        self.autosave = None;
        self.recovery_due = None;
        self.recovery_failed = false;
        self.remember_document();
        let path = doc.path().to_path_buf();
        let saved = config::load_state()
            .documents
            .remove(&config::document_key(&path))
            .unwrap_or_default();
        self.note_recent(&path);
        self.ignored = None;
        self.find.clear_results();
        let expanded = saved.expanded.into_iter().collect();
        self.load(doc, expanded, Some(saved.selected));
        self.focus_note();
        self.offer_recovery();
    }

    fn focus_note(&mut self) {
        if self.editor.node().is_some() {
            self.editor.focus = true;
        } else {
            self.tree.focus = true;
        }
    }

    /// Shows a document, with `select` or else the first note.
    fn load(&mut self, doc: Doc, expanded: HashSet<i64>, select: Option<i64>) {
        self.editor.reset(&self.ctx);
        self.tree.expanded = expanded;
        let first = doc.children(ROOT).first().copied();
        let select = select.filter(|&n| doc.exists(n)).or(first);
        self.doc = Some(doc);
        self.refresh_tree(select);
    }

    fn reload(&mut self) {
        let Some(path) = self.doc.as_ref().map(|d| d.path().to_path_buf()) else {
            return;
        };
        // On failure keep what we have; the next check tries again.
        let Ok(doc) = Doc::open(&path) else { return };
        let node = self.editor.node();
        let cursor = self.editor.selection(&self.ctx).end;
        let focused = self.editor.has_focus(&self.ctx);
        self.autosave = None;
        self.discard_recovery();
        self.find.clear_results();
        let expanded = std::mem::take(&mut self.tree.expanded);
        self.load(doc, expanded, node);
        if self.editor.node() == node {
            self.editor.select(&self.ctx, cursor..cursor);
        }
        self.editor.focus = focused;
    }

    fn remember_document(&self) {
        let Some(doc) = self.doc.as_ref() else { return };
        let expanded = &self.tree.expanded;
        let entry = DocState {
            expanded: expanded
                .iter()
                .copied()
                .filter(|&id| doc.exists(id) && !doc.children(id).is_empty())
                .collect(),
            selected: self.editor.node().unwrap_or(ROOT),
            used: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let path = config::document_key(doc.path());
        let stored = config::update_state(|state| {
            state.documents.insert(path, entry);
        });
        if let Err(e) = stored {
            eprintln!("cannot save the state of the document: {e}");
        }
    }

    fn remember_window(&self) {
        let document = self.doc.as_ref().map(|d| d.path().into());
        let (size, maximized) = self.ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map(|r| r.size()), v.maximized)
        });
        let stored = config::update_state(|state| {
            state.maximized = maximized.unwrap_or(false);
            if let Some(size) = size.filter(|_| !state.maximized) {
                (state.width, state.height) = (size.x as i32, size.y as i32);
            }
            state.tree_visible = self.tree_visible;
            if self.tree_visible {
                state.pane = self.pane as i32;
            }
            if document.is_some() {
                state.last_document = document;
            }
        });
        if let Err(e) = stored {
            eprintln!("cannot save window state: {e}");
        }
    }

    /// Copies edited text from the editor into the document.
    pub fn sync(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            self.editor.sync(doc);
        }
    }

    fn is_dirty(&self) -> bool {
        self.editor.is_modified() || self.doc.as_ref().is_some_and(Doc::is_dirty)
    }

    pub fn refresh_title(&mut self) {
        self.problem = None;
        self.dirty = self.is_dirty();
        let mark = if self.dirty { "*" } else { "" };
        let title = match self.doc.as_ref() {
            Some(d) => {
                let path = d.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let folder = path.parent().map(short_path).unwrap_or_default();
                let node = self.editor.node();
                self.path_shown = node.map(|n| d.breadcrumb(n)).unwrap_or_default();
                format!("{mark}{name} ({folder}) — cherrust {VERSION}")
            }
            None => {
                self.path_shown = "No document: use File → New or Open".into();
                format!("cherrust {VERSION}")
            }
        };
        if title != self.title {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Title(title.clone()));
            if let Some(tray) = &self.tray {
                tray.set_title(&title);
            }
            self.title = title;
        }
    }

    pub fn status(&mut self) -> String {
        let props = self
            .editor
            .node()
            .and_then(|n| self.doc.as_ref()?.get(n).cloned());
        let Some(p) = props else {
            return String::new();
        };
        let (line, column) = self.editor.position;
        let ro = if p.read_only { "  read only" } else { "" };
        let saved = match self.save_problem() {
            Some(problem) => problem,
            None if self.dirty && self.recovery_failed => "modified, no crash protection",
            None if self.dirty => "modified",
            None => "saved",
        };
        format!("{}{ro}  Ln {line}, Col {column}  {saved}", p.kind.as_str())
    }

    // ----- tray -----

    /// Adds or removes the tray icon.
    fn use_tray(&mut self, on: bool) {
        if !on {
            self.tray = None;
        } else if self.tray.is_none() {
            self.tray = tray::Tray::start(&self.ctx, &self.title);
        }
    }

    /// Escape, when nothing else needs the key: hides the window in the tray,
    /// or closes the app. With autosave, changes are saved before hiding;
    /// without, they stay unsaved, but in the recovery file.
    fn escape(&mut self) {
        if !self.can_hide || !self.tray.as_ref().is_some_and(tray::Tray::is_shown) {
            self.leave_document(Then::Quit);
        } else if self.is_dirty() && self.config.settings.autosave {
            self.save(false, false, Then::Hide);
        } else {
            self.hide_window();
        }
    }

    fn hide_window(&mut self) {
        self.remember_window();
        self.in_tray = true;
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn show_window(&mut self) {
        self.in_tray = false;
        for command in [
            ViewportCommand::Visible(true),
            ViewportCommand::Minimized(false),
            ViewportCommand::Focus,
        ] {
            self.ctx.send_viewport_cmd(command);
        }
    }

    fn check_tray(&mut self) {
        while let Some(command) = self.tray.as_ref().and_then(tray::Tray::command) {
            // An open question needs its answer first.
            if command == tray::Command::Quit && !self.is_asking() {
                self.leave_document(Then::Quit);
            } else {
                self.show_window();
            }
        }
        // Questions need the window, and without the icon there is no way back.
        let gone = !self.tray.as_ref().is_some_and(tray::Tray::is_shown);
        if self.in_tray && !self.closing && (gone || self.is_asking()) {
            self.show_window();
        }
    }

    // ----- tree -----

    /// Shows a node in the editor.
    pub fn show_node(&mut self, node: Option<i64>) {
        if let Some(doc) = self.doc.as_mut()
            && (node != self.editor.node() || node.is_none())
            && let Err(e) = self.editor.show_node(&self.ctx, doc, node)
        {
            self.error("Cannot read the node", e);
        }
        self.refresh_title();
    }

    /// Expands the way to a node and shows it.
    pub fn select(&mut self, node: i64) {
        if let Some(doc) = self.doc.as_ref() {
            self.tree.reveal(doc, node);
        }
        self.show_node(Some(node));
    }

    fn refresh_tree(&mut self, select: Option<i64>) {
        self.tree.rebuild(self.doc.as_ref());
        // Its properties may have changed, so show it even if it is shown.
        if let Some(doc) = self.doc.as_mut()
            && let Err(e) = self.editor.show_node(&self.ctx, doc, select)
        {
            self.error("Cannot read the node", e);
        }
        if let (Some(node), Some(doc)) = (select, self.doc.as_ref()) {
            self.tree.reveal(doc, node);
        }
        self.refresh_title();
    }

    /// Applies a change to the tree and shows the node it returns.
    pub fn edit_tree(&mut self, change: impl FnOnce(&mut Doc) -> Result<Option<i64>, Error>) {
        self.sync();
        let Some(doc) = self.doc.as_mut() else { return };
        match change(doc) {
            Ok(select) => {
                self.refresh_tree(select);
                self.changed();
            }
            Err(e) => self.error("Cannot change the tree", e),
        }
    }

    fn delete_node(&mut self) {
        let Some(node) = self.editor.node() else {
            return;
        };
        self.edit_tree(|doc| {
            let parent = doc.parent(node);
            let siblings = doc.children(parent);
            let i = siblings.iter().position(|&n| n == node).unwrap_or(0);
            let next = siblings
                .get(i + 1)
                .or_else(|| i.checked_sub(1).and_then(|i| siblings.get(i)))
                .copied()
                .or(Some(parent).filter(|&p| p != ROOT));
            doc.delete(node);
            Ok(next)
        });
    }

    fn move_node(&mut self, step: fn(&mut Doc, i64) -> bool) {
        if let Some(node) = self.editor.node() {
            self.edit_tree(|doc| {
                step(doc, node);
                Ok(Some(node))
            });
        }
    }

    fn ask_properties(&mut self, title: &'static str, make: Option<bool>) {
        let current = self
            .editor
            .node()
            .and_then(|n| self.doc.as_ref()?.get(n).cloned());
        let props = match (make, current) {
            (Some(_), current) => Props {
                kind: current.map_or(Kind::Text, |p| p.kind),
                ..Default::default()
            },
            (None, Some(current)) => current,
            (None, None) => return,
        };
        self.dialogs.push_back(Dialog::Properties {
            title,
            make,
            props,
            fresh: true,
            in_tree: self.ctx.memory(|m| m.has_focus(tree::id())),
        });
    }

    /// Adds a node (a child with `Some(true)`) or changes the selected one.
    pub fn set_properties(&mut self, make: Option<bool>, props: Props, in_tree: bool) {
        let selected = self.editor.node();
        self.edit_tree(|doc| {
            let id = match (make, selected) {
                (None, Some(node)) => node,
                (Some(true), Some(parent)) => doc.add_child(parent, &props.name, props.kind),
                (_, Some(sibling)) => doc.add_after(sibling, &props.name, props.kind),
                (_, None) => doc.add_child(ROOT, &props.name, props.kind),
            };
            doc.set_props(id, props);
            Ok(Some(id))
        });
        if make.is_none() && in_tree {
            self.tree.focus = true;
        } else {
            self.editor.focus = true;
        }
    }

    // ----- each frame -----

    /// Picks up changes that another program made to the document.
    fn check_disk(&mut self) {
        // Not under an open dialog: it may refer to nodes that would change.
        if self.is_asking() {
            return;
        }
        let changed = self.doc.as_ref().filter(|d| d.changed_on_disk());
        let now = changed.and_then(Doc::disk_stamp);
        let before = std::mem::replace(&mut self.seen, now);
        // Wait until two checks agree, so a file still being written is left alone.
        if now.is_none() || now != before || now == self.ignored {
            if now != before {
                self.refresh_title();
            }
            return;
        }
        if !self.is_dirty() {
            return self.reload();
        }
        // Ask when the window is back.
        if self.in_tray {
            return;
        }
        self.ignored = now;
        // Enter keeps the changes: the question may come up while typing.
        self.ask(
            "The file was changed by another program",
            "You also have unsaved changes. Reload discards them. If you keep yours, notes you have \
             not opened yet show the other program's version, and saving asks before overwriting it.",
            vec![("Keep mine", Answer::Nothing), ("Reload", Answer::Reload)],
            0,
        );
    }

    fn timers(&mut self) {
        let now = Instant::now();
        if self.autosave.is_some_and(|(due, _)| due <= now) {
            self.autosave = None;
            self.autosave_now();
        }
        if self.recovery_due.is_some_and(|due| due <= now) {
            self.write_recovery();
        }
        let watching = self.config.settings.watch_file;
        if watching && self.next_check <= now {
            self.next_check = now + CHECK_EVERY;
            self.check_disk();
        }
        let next = [
            self.autosave.map(|(due, _)| due),
            self.recovery_due,
            watching.then_some(self.next_check),
        ];
        if let Some(next) = next.into_iter().flatten().min() {
            self.ctx
                .request_repaint_after(next.saturating_duration_since(Instant::now()));
        }
    }

    /// Stops the cursor when idle: each blink draws the whole window.
    fn blink(&mut self) {
        let now = Instant::now();
        if self.ctx.input(|i| !i.events.is_empty()) {
            self.last_input = now;
        }
        let blink = self.last_input.elapsed() < BLINK_FOR;
        if self.ctx.global_style().visuals.text_cursor.blink != blink {
            self.ctx
                .all_styles_mut(|s| s.visuals.text_cursor.blink = blink);
        }
    }

    /// Looks for characters that our fonts lack, and then lets egui find
    /// system fonts for them. That is slow to start, and rarely needed.
    fn check_glyphs(&mut self) {
        if self.fallback || self.glyphs_checked == self.editor.revision {
            return;
        }
        let first = self.glyphs_checked == u64::MAX;
        self.glyphs_checked = self.editor.revision;
        let s = &self.config.settings;
        let lacks = |text: &str, font: &egui::FontId| {
            let unusual = |c: &char| *c > '\u{24f}' && !c.is_control();
            !text.is_ascii()
                && self
                    .ctx
                    .fonts_mut(|f| text.chars().filter(unusual).any(|c| !f.has_glyph(font, c)))
        };
        let names = || match self.doc.as_ref() {
            Some(d) => d.walk().into_iter().map(|n| d.name(n)).collect(),
            None => String::new(),
        };
        if lacks(self.editor.text(), &theme::editor_font(s))
            || lacks(&self.path_shown, &theme::tree_font(s))
            || (first && lacks(&names(), &theme::tree_font(s)))
        {
            self.fallback = true;
            let fonts = egui_system_font_provider::SystemFontProvider::new();
            self.ctx.add_font_provider(std::sync::Arc::new(fonts));
        }
    }
}

impl eframe::App for App {
    /// Also called while the window is hidden. Nothing may be drawn here.
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.tick(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl App {
    fn tick(&mut self, ctx: &Context) {
        if let Some(result) = self.picker.as_ref().and_then(Picker::result)
            && let Some(picker) = self.picker.take()
            && let Some(path) = result
        {
            self.picked(picker.pick, path);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            if !self.is_asking() {
                self.leave_document(Then::Quit);
            }
            if !self.closing {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        if self.config.settings.theme == "auto" && self.is_system_dark() != self.system_dark {
            self.apply_settings();
        }
        self.timers();
        self.check_tray();
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        self.blink();
        self.handle_keys();
        self.check_glyphs();
        window::show(self, ui);
        let ctx = ui.ctx().clone();
        dialogs::show(self, &ctx);
        self.keep_focus(&ctx);
    }

    /// egui takes the focus away on Escape and on a click elsewhere, for
    /// example on the toolbar. Gives it back to the text or the tree,
    /// whichever had it last, so that typing always goes somewhere.
    fn keep_focus(&mut self, ctx: &Context) {
        if self.editor.has_focus(ctx) {
            self.tree_was_focused = false;
        } else if ctx.memory(|m| m.has_focus(tree::id())) {
            self.tree_was_focused = true;
        } else if ctx.memory(|m| m.focused().is_none())
            && !self.is_asking()
            && !Popup::is_any_open(ctx)
        {
            let has_text = self.editor.node().is_some();
            let wanted = if self.tree_visible && (self.tree_was_focused || !has_text) {
                &mut self.tree.focus
            } else if has_text {
                &mut self.editor.focus
            } else {
                return;
            };
            *wanted = true;
            ctx.request_repaint();
        }
    }
}

/// Whether to take the focus that was asked for. Behind a dialog, and in the
/// frame after it closed, egui would take it away again.
fn take_focus(ctx: &Context, wanted: &mut bool) -> bool {
    ctx.memory(|m| m.top_modal_layer().is_none()) && std::mem::take(wanted)
}

/// The path with the home folder written as `~`.
pub fn short_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if home.is_empty() => rest.display().to_string(),
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
