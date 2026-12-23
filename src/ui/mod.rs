//! Main window and actions.

mod dialogs;
mod editor;
mod find;
mod menu;
mod recovery;
mod save;
#[cfg(test)]
mod tests;
mod theme;
mod toolbar;
mod tray;
mod tree;

use cherrust::core::config::{self, Config, DocState};
use cherrust::core::doc::{Doc, Error, Kind, Props, ROOT};
use cherrust::core::export;
use gtk::{gdk, gio, glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const APP_ID: &str = "io.github.cherrust";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Actions that only apply while the editor has focus.
const EDITOR_ACTIONS: &[&str] = &[
    "undo",
    "redo",
    "delete-line",
    "duplicate-line",
    "line-up",
    "line-down",
];

/// Actions that switch something on and off, shown as checks in the menu.
const TOGGLES: &[&str] = &[
    "toggle-autosave",
    "toggle-watch",
    "toggle-tree",
    "toggle-wrap",
    "toggle-line-numbers",
    "toggle-toolbar",
    "theme-auto",
    "theme-light",
    "theme-dark",
    "icons-stars",
    "icons-type",
    "icons-none",
];

pub struct App {
    pub app: gtk::Application,
    pub window: gtk::ApplicationWindow,
    pub config: RefCell<Config>,
    pub doc: RefCell<Option<Doc>>,
    pub tree: tree::Tree,
    pub editor: editor::Editor,
    pub find: find::Find,
    paned: gtk::Paned,
    status_left: gtk::Label,
    status_right: gtk::Label,
    recent_menu: gio::Menu,
    /// The outside change seen at the last check, and the one the user chose
    /// to ignore.
    seen: Cell<Option<(SystemTime, u64)>>,
    ignored: Cell<Option<(SystemTime, u64)>>,
    css: gtk::CssProvider,
    closing: Cell<bool>,
    /// Present only with "minimize_to_tray".
    tray: RefCell<Option<tray::Tray>>,
    /// The window is hidden, and the tray icon brings it back.
    in_tray: Cell<bool>,
    toolbar: gtk::Box,
    autosave_toggle: gtk::CheckButton,
    /// Present only while the theme is "auto".
    system: RefCell<Option<theme::System>>,
    initial_theme: String,
    /// Runs while the file is watched.
    watcher: RefCell<Option<glib::SourceId>>,
    /// Pending autosave, and when the first unsaved change was made.
    pending: RefCell<Option<(glib::SourceId, Instant)>>,
    /// Set after a failed autosave, so that the error is shown only once.
    autosave_failed: Cell<bool>,
    /// Pending write of the recovery file.
    recovery: RefCell<Option<glib::SourceId>>,
    /// Why the document cannot be saved, and when that was checked.
    problem: Cell<Option<(Instant, Option<&'static str>)>>,
}

pub fn run() -> glib::ExitCode {
    // The Cairo renderer starts faster than GL or Vulkan and a text UI does
    // not need either. Set GSK_RENDERER to override.
    if std::env::var_os("GSK_RENDERER").is_none() {
        // SAFETY: no other thread exists yet.
        unsafe {
            std::env::set_var("GSK_RENDERER", "cairo");
            if std::env::var_os("GDK_DISABLE").is_none() {
                std::env::set_var("GDK_DISABLE", "gl,vulkan");
            }
        }
    }
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE | gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    app.connect_activate(|app| {
        start(app, None);
    });
    app.connect_open(|app, files, _| {
        start(app, files.first().and_then(|f| f.path()));
    });
    app.run()
}

fn start(app: &gtk::Application, file: Option<PathBuf>) {
    let this = App::new(app);
    this.apply_settings();
    this.window.present();
    let last = config::load_state().last_document;
    let reopen = this.config.borrow().settings.reopen_last_document;
    match file.or_else(|| last.filter(|p| reopen && p.exists())) {
        Some(path) if path.exists() => this.open(&path),
        Some(path) => this.create(&path),
        None => this.show_node(None),
    }
    this.report_problems();
}

impl App {
    fn new(app: &gtk::Application) -> Rc<App> {
        let config = Config::load();
        let state = config::load_state();

        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("cherrust")
            .icon_name(APP_ID)
            .default_width(state.width)
            .default_height(state.height)
            .maximized(state.maximized)
            .build();
        let tree = tree::Tree::new();
        let editor = editor::Editor::new();
        let find = find::Find::new();

        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&editor.scroll);
        right.append(&find.root);
        let paned = gtk::Paned::builder()
            .start_child(&tree.scroll)
            .end_child(&right)
            .position(state.pane)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .vexpand(true)
            .build();
        tree.scroll.set_visible(state.tree_visible);

        let status_left = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let status_right = gtk::Label::builder().xalign(1.0).build();
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        status.add_css_class("statusbar");
        status.append(&status_left);
        status.append(&status_right);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let recent_menu = gio::Menu::new();
        root.append(&gtk::PopoverMenuBar::from_model(Some(&menu::menu(
            &recent_menu,
        ))));
        let (toolbar, autosave_toggle) = toolbar::build();
        root.append(&toolbar);
        root.append(&paned);
        root.append(&status);
        window.set_child(Some(&root));

        let css = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let this = Rc::new(App {
            app: app.clone(),
            window,
            config: RefCell::new(config),
            doc: RefCell::new(None),
            tree,
            editor,
            find,
            paned,
            status_left,
            status_right,
            recent_menu,
            seen: Cell::new(None),
            ignored: Cell::new(None),
            css,
            closing: Cell::new(false),
            tray: Default::default(),
            in_tray: Cell::new(false),
            toolbar,
            autosave_toggle,
            system: Default::default(),
            initial_theme: theme::initial_theme(),
            watcher: Default::default(),
            pending: Default::default(),
            autosave_failed: Cell::new(false),
            recovery: Default::default(),
            problem: Cell::new(None),
        });
        this.install_actions();
        let open_recent = gio::SimpleAction::new("open-recent", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(&this);
        open_recent.connect_activate(move |_, target| {
            let (Some(app), Some(path)) = (
                weak.upgrade(),
                target.and_then(|t| t.str().map(PathBuf::from)),
            ) else {
                return;
            };
            if path.exists() {
                app.leave_document(move |app| app.open(&path));
            } else {
                app.error(
                    "Cannot open the document",
                    format!("{} no longer exists", path.display()),
                );
            }
        });
        this.window.add_action(&open_recent);
        this.fill_recent();
        let app_ref = this.clone();
        this.autosave_toggle.connect_toggled(move |button| {
            let on = app_ref.config.borrow().settings.autosave;
            if button.is_active() != on {
                app_ref.run_action("toggle-autosave");
            }
        });
        let weak = Rc::downgrade(&this);
        this.tree.scroll.connect_visible_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.show_toggles();
            }
        });
        let weak = Rc::downgrade(&this);
        this.window.connect_title_notify(move |_| {
            if let Some(app) = weak.upgrade()
                && let Some(tray) = app.tray.borrow().as_ref()
            {
                tray.title_changed();
            }
        });
        tree::connect(&this);
        editor::connect(&this);
        find::connect(&this);

        // Bubble phase: menus, the find bar and the like get Escape first.
        let keys = gtk::EventControllerKey::new();
        let app_ref = this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let held = gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SHIFT_MASK;
            if key != gdk::Key::Escape || modifiers.intersects(held) {
                return glib::Propagation::Proceed;
            }
            // An open menu or drop-down closes before anything else.
            let popover = gtk::prelude::GtkWindowExt::focus(&app_ref.window)
                .and_then(|w| w.ancestor(gtk::Popover::static_type()))
                .and_downcast::<gtk::Popover>();
            if let Some(popover) = popover.filter(|p| p.is_visible()) {
                popover.popdown();
            } else if app_ref.find.root.is_visible() {
                // The focus is outside the find bar: close that first.
                app_ref.find.close(&app_ref);
            } else if app_ref.config.borrow().settings.close_on_escape {
                if app_ref.tray.borrow().as_ref().is_some_and(|t| t.is_shown()) {
                    app_ref.minimize_to_tray();
                } else {
                    // Like the close button. Saving is synchronous, so it is
                    // complete before the window goes away.
                    app_ref.window.close();
                }
            }
            glib::Propagation::Stop
        });
        this.window.add_controller(keys);

        let app_ref = this.clone();
        this.window.connect_close_request(move |_| {
            if app_ref.closing.get() {
                return glib::Propagation::Proceed;
            }
            app_ref.quit();
            // With nothing to ask, quit has already finished. GTK ignores a
            // close() made from inside this handler, so let this one proceed.
            if app_ref.closing.get() {
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        });
        this
    }

    /// Applies fonts, theme, editor options, shortcuts and the toolbar.
    pub fn apply_settings(self: &Rc<Self>) {
        let system_dark = self.follow_system(self.config.borrow().settings.theme == "auto");
        let theme = self.config.borrow_mut().theme(system_dark);
        let config = self.config.borrow();
        let s = &config.settings;
        theme::apply(&self.css, &theme, s);
        self.editor.apply(s, &theme);
        self.find
            .set_color(self, theme::color(&theme.search_match_bg));
        if self.tree.set_icons(s.tree_icons) {
            self.tree.refresh(self, self.editor.node());
        }

        for (action, _) in config::SHORTCUTS {
            if !EDITOR_ACTIONS.contains(action) {
                let keys = s.accelerators(action);
                let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
                self.app
                    .set_accels_for_action(&format!("win.{action}"), &keys);
            }
        }
        self.editor.set_shortcuts(s, EDITOR_ACTIONS);

        self.toolbar.set_visible(s.toolbar);
        self.autosave_toggle.set_active(s.autosave);
        toolbar::add_shortcut_hints(&self.toolbar, s);
        if !s.autosave {
            self.cancel_autosave();
        }
        self.watch(s.watch_file);
        self.use_tray(s.minimize_to_tray);
        self.show_toggles();
    }

    /// Updates the checks in the menu.
    fn show_toggles(&self) {
        // While settings are being changed: they are applied afterwards.
        let Ok(config) = self.config.try_borrow() else {
            return;
        };
        let s = &config.settings;
        for name in TOGGLES {
            let on = match *name {
                "toggle-autosave" => s.autosave,
                "toggle-watch" => s.watch_file,
                "toggle-tree" => self.tree.scroll.get_visible(),
                "toggle-wrap" => s.line_wrap,
                "toggle-line-numbers" => s.line_numbers,
                "toggle-toolbar" => s.toolbar,
                "theme-auto" => s.theme == "auto",
                "theme-light" => s.theme == "light",
                "theme-dark" => s.theme == "dark",
                "icons-stars" => s.tree_icons == config::TreeIcons::Stars,
                "icons-type" => s.tree_icons == config::TreeIcons::Type,
                "icons-none" => s.tree_icons == config::TreeIcons::None,
                _ => unreachable!("toggle {name}"),
            };
            let action = self.window.lookup_action(name);
            if let Some(action) = action.and_downcast::<gio::SimpleAction>() {
                action.set_state(&on.to_variant());
            }
        }
    }

    /// Starts or stops listening to the desktop's light or dark preference,
    /// and returns it while listening.
    fn follow_system(self: &Rc<Self>, on: bool) -> bool {
        if !on {
            self.system.take();
            return false;
        }
        let mut system = self.system.borrow_mut();
        let system = system.get_or_insert_with(|| {
            let weak = Rc::downgrade(self);
            theme::System::new(&self.initial_theme, move || {
                if let Some(app) = weak.upgrade() {
                    app.apply_settings();
                }
            })
        });
        system.is_dark()
    }

    /// Adds or removes the tray icon.
    fn use_tray(self: &Rc<Self>, on: bool) {
        if !on {
            self.tray.take();
        } else if self.tray.borrow().is_none() {
            match tray::Tray::new(self) {
                Ok(tray) => {
                    self.tray.replace(Some(tray));
                }
                Err(e) => eprintln!("cannot use the system tray: {e}"),
            }
        }
    }

    /// Hides the window and keeps running. With autosave, changes are saved
    /// first; without, they stay as they are, unsaved but in the recovery file.
    fn minimize_to_tray(self: &Rc<Self>) {
        let hide = |app: &Rc<App>| {
            app.remember_window();
            app.in_tray.set(true);
            app.window.set_visible(false);
        };
        if self.is_dirty() && self.config.borrow().settings.autosave {
            self.save_then(hide);
        } else {
            hide(self);
        }
    }

    fn show_window(&self) {
        self.in_tray.set(false);
        self.window.present();
    }

    fn quit_from_tray(self: &Rc<Self>) {
        // Questions need the window, and an open one needs its answer first.
        let asking = dialog_open();
        if asking || self.is_dirty() {
            self.show_window();
        }
        if !asking {
            self.quit();
        }
    }

    /// Starts or stops looking for outside changes every two seconds.
    fn watch(self: &Rc<Self>, on: bool) {
        match (on, self.watcher.take()) {
            (true, Some(running)) => {
                self.watcher.replace(Some(running));
            }
            (true, None) => {
                let weak = Rc::downgrade(self);
                let source = glib::timeout_add_seconds_local(2, move || match weak.upgrade() {
                    Some(app) => {
                        app.check_disk();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                });
                self.watcher.replace(Some(source));
            }
            (false, Some(running)) => running.remove(),
            (false, None) => {}
        }
    }

    fn report_problems(&self) {
        let problems = std::mem::take(&mut self.config.borrow_mut().problems);
        if !problems.is_empty() {
            dialogs::message(
                &self.window,
                "Configuration problem, using defaults",
                &problems.join("\n"),
            );
        }
    }

    fn change_settings(self: &Rc<Self>, change: impl FnOnce(&mut config::Settings)) {
        {
            let mut config = self.config.borrow_mut();
            // Start from the file, so that edits made by hand are not lost.
            *config = Config::load();
            change(&mut config.settings);
            config.save();
        }
        self.apply_settings();
        self.report_problems();
    }

    // ----- documents -----

    /// Runs `f` on the open document, if any.
    pub fn with_doc<R>(&self, f: impl FnOnce(&Doc) -> R) -> Option<R> {
        self.doc.borrow().as_ref().map(f)
    }

    /// Runs `f` on the open document, if any, for a change. `f` must not
    /// call back into the app: the document stays borrowed meanwhile.
    pub fn with_doc_mut<R>(&self, f: impl FnOnce(&mut Doc) -> R) -> Option<R> {
        self.doc.borrow_mut().as_mut().map(f)
    }

    pub fn error(&self, title: &str, e: impl std::fmt::Display) {
        dialogs::message(&self.window, title, &e.to_string());
    }

    fn create(self: &Rc<Self>, path: &Path) {
        match Doc::create(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => {
                self.keep_protected();
                self.error("Cannot create the document", e);
            }
        }
    }

    /// The document stays open after all: if its changes were given up to
    /// open another one, protect them again.
    fn keep_protected(self: &Rc<Self>) {
        if self.is_dirty() {
            self.schedule_recovery();
        }
    }

    pub fn open(self: &Rc<Self>, path: &Path) {
        match Doc::open(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => {
                self.keep_protected();
                self.error("Cannot open the document", e);
            }
        }
    }

    fn fill_recent(&self) {
        self.recent_menu.remove_all();
        let files = gio::Menu::new();
        for path in config::recent() {
            let Some(text) = path.to_str() else { continue };
            // A single underscore would be read as a mnemonic.
            let item = gio::MenuItem::new(Some(&short_path(&path).replace('_', "__")), None);
            item.set_action_and_target_value(Some("win.open-recent"), Some(&text.to_variant()));
            files.append_item(&item);
        }
        self.recent_menu.append_section(None, &files);
        let clear = gio::Menu::new();
        clear.append(Some("_Clear List"), Some("win.clear-recent"));
        self.recent_menu.append_section(None, &clear);
    }

    fn note_recent(&self, path: &Path) {
        if let Err(e) = config::add_recent(path) {
            eprintln!("cannot store recent documents: {e}");
        }
        self.fill_recent();
    }

    /// Picks up changes that another program made to the document.
    fn check_disk(self: &Rc<Self>) {
        // Not under an open dialog: it may refer to nodes that would change.
        if dialog_open() {
            return;
        }
        let now = match self.doc.borrow().as_ref() {
            Some(doc) if doc.changed_on_disk() => doc.disk_stamp(),
            _ => None,
        };
        let before = self.seen.replace(now);
        // Wait until two checks agree, so a file still being written is left alone.
        if now.is_none() || now != before || now == self.ignored.get() {
            if now != before {
                self.update_title();
            }
            return;
        }
        if !self.is_dirty() {
            self.reload();
            return;
        }
        // Ask when the window is back.
        if self.in_tray.get() {
            return;
        }
        self.ignored.set(now);
        let app = self.clone();
        // Enter keeps the changes: the question may come up while typing.
        dialogs::choose(
            &self.window,
            "The file was changed by another program",
            "You also have unsaved changes. Reload discards them. If you keep yours, notes you have not \
             opened yet show the other program's version, and saving asks before overwriting it.",
            &["Keep mine", "Reload"],
            0,
            move |answer| {
                if answer == 1 {
                    app.reload();
                }
            },
        );
    }

    fn reload(self: &Rc<Self>) {
        let Some(path) = self.with_doc(|d| d.path().to_path_buf()) else {
            return;
        };
        // On failure keep what we have; the next check tries again.
        let Ok(doc) = Doc::open(&path) else { return };
        let node = self.editor.node();
        let buffer = self.editor.view.buffer();
        let cursor = buffer.cursor_position();
        let focused = self.editor.view.has_focus();
        let expanded = self.tree.expanded().into_iter().collect();
        self.cancel_autosave();
        self.discard_recovery();
        self.editor.reset();
        self.find.clear_results();
        let select = node
            .filter(|&n| doc.exists(n))
            .or_else(|| doc.children(ROOT).first().copied());
        self.doc.replace(Some(doc));
        self.tree.load(self, expanded, select);
        if select == node {
            let buffer = self.editor.view.buffer();
            buffer.place_cursor(&buffer.iter_at_offset(cursor));
        }
        if focused {
            self.editor.view.grab_focus();
        }
        self.update_title();
    }

    fn export(self: &Rc<Self>, what: &str) {
        if self.with_doc(|_| ()).is_none() {
            return;
        }
        self.sync();
        let app = self.clone();
        if what == "export-node" {
            let Some(node) = self.editor.node() else {
                return;
            };
            let name = self.with_doc(|d| {
                let p = d.get(node)?;
                Some(format!(
                    "{}.{}",
                    export::file_stem(&p.name),
                    export::extension(p.kind)
                ))
            });
            let Some(name) = name.flatten() else { return };
            dialogs::save_any(&self.window, &name, move |path| {
                let result = app.with_doc(|d| export::node(d, node, &path));
                if let Some(Err(e)) = result {
                    app.error("Export failed", e);
                }
            });
            return;
        }
        let root = if what == "export-all" {
            Some(ROOT)
        } else {
            self.editor.node()
        };
        let Some(root) = root else { return };
        dialogs::pick_folder(&self.window, "Export into folder", move |folder| {
            let result = app.with_doc(|d| export::tree(d, root, &folder));
            match result {
                Some(Ok((target, count))) => dialogs::message(
                    &app.window,
                    "Exported",
                    &format!("{count} files in {}", target.display()),
                ),
                Some(Err(e)) => app.error("Export failed", e),
                None => {}
            }
        });
    }

    fn set_doc(self: &Rc<Self>, doc: Doc) {
        self.cancel_autosave();
        self.cancel_recovery();
        self.remember_document();
        let path = doc.path().to_path_buf();
        let saved = config::load_state()
            .documents
            .remove(&path.display().to_string())
            .unwrap_or_default();
        let expanded: HashSet<i64> = saved.expanded.into_iter().collect();
        let selected = saved.selected;
        self.note_recent(&path);
        self.ignored.set(None);
        self.editor.reset();
        self.find.clear_results();
        let first = if doc.exists(selected) {
            Some(selected)
        } else {
            doc.children(ROOT).first().copied()
        };
        self.doc.replace(Some(doc));
        self.tree.load(self, expanded, first);
        if first.is_some() {
            self.editor.view.grab_focus();
        } else {
            self.tree.focus();
        }
        self.update_title();
        self.offer_recovery();
    }

    fn remember_document(&self) {
        let doc = self.doc.borrow();
        let Some(doc) = doc.as_ref() else { return };
        let path = doc.path();
        let expanded = self
            .tree
            .expanded()
            .into_iter()
            .filter(|&id| doc.exists(id))
            .collect();
        let selected = self.editor.node().unwrap_or(ROOT);
        let used = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let entry = DocState {
            expanded,
            selected,
            used,
        };
        let stored = config::update_state(|state| {
            state.documents.insert(path.display().to_string(), entry);
        });
        if let Err(e) = stored {
            eprintln!("cannot save the state of the document: {e}");
        }
    }

    /// Copies edited text from the editor into the document.
    pub fn sync(&self) {
        self.with_doc_mut(|doc| self.editor.sync(doc));
    }

    pub fn is_dirty(&self) -> bool {
        self.editor.is_modified() || self.doc.borrow().as_ref().is_some_and(Doc::is_dirty)
    }

    // ----- display -----

    pub fn update_title(&self) {
        self.problem.set(None);
        let doc = self.doc.borrow();
        let mark = if self.editor.is_modified() || doc.as_ref().is_some_and(Doc::is_dirty) {
            "*"
        } else {
            ""
        };
        match doc.as_ref() {
            Some(d) => {
                let path = d.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let folder = path.parent().map(short_path).unwrap_or_default();
                self.window.set_title(Some(&format!(
                    "{mark}{name} ({folder}) — cherrust {VERSION}"
                )));
                let node = self.editor.node();
                self.status_left
                    .set_text(&node.map(|n| d.breadcrumb(n)).unwrap_or_default());
            }
            None => {
                self.window.set_title(Some(&format!("cherrust {VERSION}")));
                self.status_left
                    .set_text("No document: use File → New or Open");
            }
        }
        drop(doc);
        self.update_position();
    }

    pub fn update_position(&self) {
        let Some(node) = self.editor.node() else {
            self.status_right.set_text("");
            return;
        };
        let doc = self.doc.borrow();
        let Some(c) = doc.as_ref().and_then(|d| d.get(node)) else {
            return;
        };
        let (line, column) = self.editor.position();
        let ro = if c.read_only { "  read only" } else { "" };
        let saved = if let Some(problem) = self.save_problem() {
            problem
        } else if self.window.title().is_some_and(|t| t.starts_with('*')) {
            "modified"
        } else {
            "saved"
        };
        self.status_right.set_text(&format!(
            "{}{ro}  Ln {line}, Col {column}  {saved}",
            c.kind.as_str()
        ));
    }

    /// Shows a node in the editor.
    pub fn show_node(&self, node: Option<i64>) {
        let result = match self.doc.borrow_mut().as_mut() {
            Some(doc) => self.editor.show(doc, node),
            None => {
                self.editor.reset();
                Ok(())
            }
        };
        if let Err(e) = result {
            self.error("Cannot read the node", e);
        }
        self.update_title();
    }

    // ----- actions -----

    fn install_actions(self: &Rc<Self>) {
        for (name, _) in config::SHORTCUTS {
            let action = if TOGGLES.contains(name) {
                gio::SimpleAction::new_stateful(name, None, &false.to_variant())
            } else {
                gio::SimpleAction::new(name, None)
            };
            let app = self.clone();
            let name = *name;
            action.connect_activate(move |_, _| app.run_action(name));
            self.window.add_action(&action);
        }
    }

    /// Applies a change to the tree and shows `select` afterwards.
    pub fn edit_tree(self: &Rc<Self>, change: impl FnOnce(&mut Doc) -> Result<Option<i64>, Error>) {
        self.sync();
        let result = match self.doc.borrow_mut().as_mut() {
            Some(doc) => change(doc),
            None => return,
        };
        match result {
            Ok(select) => {
                self.tree.refresh(self, select);
                self.changed();
            }
            Err(e) => self.error("Cannot change the tree", e),
        }
        self.update_title();
    }

    fn add_node(self: &Rc<Self>, child: bool) {
        if self.with_doc(|_| ()).is_none() {
            return;
        }
        let selected = self.editor.node();
        let kind = selected
            .and_then(|n| self.with_doc(|d| d.get(n).map(|p| p.kind)).flatten())
            .unwrap_or(Kind::Text);
        let app = self.clone();
        let blank = Props {
            kind,
            ..Default::default()
        };
        dialogs::properties(&self.window, "New node", &blank, move |p| {
            app.edit_tree(|doc| {
                let id = match selected {
                    Some(parent) if child => doc.add_child(parent, &p.name, p.kind),
                    Some(sibling) => doc.add_after(sibling, &p.name, p.kind),
                    None => doc.add_child(ROOT, &p.name, p.kind),
                };
                doc.set_props(id, p);
                Ok(Some(id))
            });
            app.editor.view.grab_focus();
        });
    }

    fn edit_properties(self: &Rc<Self>) {
        let Some(node) = self.editor.node() else {
            return;
        };
        let Some(current) = self.with_doc(|d| d.get(node).cloned()).flatten() else {
            return;
        };
        let app = self.clone();
        dialogs::properties(&self.window, "Node properties", &current, move |p| {
            // The tree is built again, which loses the row with the focus.
            let in_tree = gtk::prelude::GtkWindowExt::focus(&app.window)
                .is_some_and(|w| w.is_ancestor(&app.tree.scroll));
            app.edit_tree(|doc| {
                doc.set_props(node, p.clone());
                Ok(Some(node))
            });
            app.show_node(Some(node));
            if in_tree {
                app.tree.focus();
            }
        });
    }

    /// Moves the node to the trash, from where it can be restored.
    fn delete_node(self: &Rc<Self>) {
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

    fn move_node(self: &Rc<Self>, step: fn(&mut Doc, i64) -> bool) {
        let Some(node) = self.editor.node() else {
            return;
        };
        self.edit_tree(|doc| {
            step(doc, node);
            Ok(Some(node))
        });
    }

    fn run_action(self: &Rc<Self>, name: &str) {
        match name {
            // The file is chosen first: cancelling that must not cost anything.
            "new" => {
                let app = self.clone();
                dialogs::save_file(&self.window, None, "notes.crb", move |path| {
                    app.leave_document(move |app| app.create(&path));
                });
            }
            "open" => {
                let app = self.clone();
                dialogs::open_file(&self.window, move |path| {
                    app.leave_document(move |app| app.open(&path));
                });
            }
            "save" => self.save_then(|_| {}),
            "save-as" => self.save_as_then(false, Rc::new(|_| {})),
            "quit" => self.quit(),
            "export-node" | "export-subtree" | "export-all" => self.export(name),
            "import-recovery" => self.choose_recovery(),
            "clear-recent" => {
                if let Err(e) = config::clear_recent() {
                    self.error("Cannot clear the list", e);
                }
                self.fill_recent();
            }
            "undo" => self.editor.undo(),
            "redo" => self.editor.redo(),
            "delete-line" => self.editor.delete_line(),
            "duplicate-line" => self.editor.duplicate_line(),
            "line-up" => self.editor.move_line(false),
            "line-down" => self.editor.move_line(true),
            "add-node" => self.add_node(false),
            "add-subnode" => self.add_node(true),
            "duplicate-node" => {
                let Some(node) = self.editor.node() else {
                    return;
                };
                self.edit_tree(|doc| doc.duplicate(node));
            }
            "node-properties" => self.edit_properties(),
            "delete-node" => self.delete_node(),
            "trash" => dialogs::trash(self),
            "node-up" => self.move_node(Doc::move_up),
            "node-down" => self.move_node(Doc::move_down),
            "node-left" => self.move_node(Doc::move_left),
            "node-right" => self.move_node(Doc::move_right),
            "undo-move" => {
                let current = self.editor.node();
                self.edit_tree(|doc| Ok(doc.undo_move().or(current)));
            }
            "expand-all" => self.tree.expand_all(self),
            "collapse-all" => self.tree.collapse_all(self),
            "find" => self.find.open(self, false),
            "replace" => self.find.open(self, true),
            "find-all" => self.find.open_all(self),
            "find-next" => self.find.step(self, true),
            "find-previous" => self.find.step(self, false),
            "find-names" | "jump" => dialogs::jump(self),
            "toggle-tree" => self
                .tree
                .scroll
                .set_visible(!self.tree.scroll.get_visible()),
            "toggle-focus" => {
                if self.editor.view.has_focus() {
                    self.tree.scroll.set_visible(true);
                    self.tree.focus();
                } else {
                    self.editor.view.grab_focus();
                }
            }
            "toggle-wrap" => self.change_settings(|s| s.line_wrap = !s.line_wrap),
            "toggle-line-numbers" => self.change_settings(|s| s.line_numbers = !s.line_numbers),
            "theme-auto" => self.change_settings(|s| s.theme = "auto".into()),
            "theme-light" => self.change_settings(|s| s.theme = "light".into()),
            "theme-dark" => self.change_settings(|s| s.theme = "dark".into()),
            "toggle-autosave" => {
                self.change_settings(|s| s.autosave = !s.autosave);
                if self.is_dirty() {
                    self.changed();
                }
            }
            "toggle-watch" => self.change_settings(|s| s.watch_file = !s.watch_file),
            "toggle-toolbar" => self.change_settings(|s| s.toolbar = !s.toolbar),
            "icons-stars" => self.change_settings(|s| s.tree_icons = config::TreeIcons::Stars),
            "icons-type" => self.change_settings(|s| s.tree_icons = config::TreeIcons::Type),
            "icons-none" => self.change_settings(|s| s.tree_icons = config::TreeIcons::None),
            "zoom-in" => {
                self.change_settings(|s| s.editor_font_size = (s.editor_font_size + 1).min(72))
            }
            "zoom-out" => self.change_settings(|s| {
                s.editor_font_size = s.editor_font_size.saturating_sub(1).max(6)
            }),
            "zoom-reset" => self.change_settings(|s| {
                s.editor_font_size = config::Settings::default().editor_font_size
            }),
            "open-config" => {
                let uri = gio::File::for_path(config::config_dir()).uri();
                if let Err(e) =
                    gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
                {
                    self.error("Cannot open the settings folder", e);
                }
            }
            "about" => dialogs::about(&self.window),
            _ => unreachable!("action {name}"),
        }
    }
}

fn dialog_open() -> bool {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .any(|w| w.is_modal() && w.is_visible())
}

/// The path with the home folder written as `~`.
fn short_path(path: &Path) -> String {
    match path.strip_prefix(glib::home_dir()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
