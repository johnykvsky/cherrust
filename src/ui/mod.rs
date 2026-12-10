//! Main window and actions.

mod dialogs;
mod editor;
mod find;
mod menu;
mod recovery;
mod theme;
mod toolbar;
mod tree;

use cherrust::core::config::{self, Config, DocState, State};
use cherrust::core::doc::{Doc, Error, Kind, Props, ROOT};
use cherrust::core::export;
use gtk4 as gtk;
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

pub const APP_ID: &str = "io.github.cherrust";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Actions that only apply while the editor has focus.
const EDITOR_ACTIONS: &[&str] = &["undo", "redo", "delete-line", "duplicate-line", "line-up", "line-down"];

pub struct App {
    pub app: gtk::Application,
    pub window: gtk::ApplicationWindow,
    pub config: RefCell<Config>,
    pub state: RefCell<State>,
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
    let last = this.state.borrow().last_document.clone();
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

        let status_left = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build();
        let status_right = gtk::Label::builder().xalign(1.0).build();
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        status.add_css_class("statusbar");
        status.append(&status_left);
        status.append(&status_right);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let recent_menu = gio::Menu::new();
        root.append(&gtk::PopoverMenuBar::from_model(Some(&menu::menu(&recent_menu))));
        let (toolbar, autosave_toggle) = toolbar::build();
        root.append(&toolbar);
        root.append(&paned);
        root.append(&status);
        window.set_child(Some(&root));

        let css = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }

        let this = Rc::new(App {
            app: app.clone(),
            window,
            config: RefCell::new(config),
            state: RefCell::new(state),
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
            toolbar,
            autosave_toggle,
            system: Default::default(),
            initial_theme: theme::initial_theme(),
            watcher: Default::default(),
            pending: Default::default(),
            autosave_failed: Cell::new(false),
            recovery: Default::default(),
        });
        this.install_actions();
        let open_recent = gio::SimpleAction::new("open-recent", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(&this);
        open_recent.connect_activate(move |_, target| {
            let (Some(app), Some(path)) = (weak.upgrade(), target.and_then(|t| t.str().map(PathBuf::from))) else { return };
            app.leave_document(move |app| {
                if path.exists() {
                    app.open(&path);
                } else {
                    app.error("Cannot open the document", format!("{} no longer exists", path.display()));
                }
            });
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
        tree::connect(&this);
        editor::connect(&this);
        find::connect(&this);

        // Bubble phase: menus, the find bar and the like get Escape first.
        let keys = gtk::EventControllerKey::new();
        let app_ref = this.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let held = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SHIFT_MASK;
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
                // Like the close button. Saving is synchronous, so it is
                // complete before the window goes away.
                app_ref.window.close();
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
        if self.tree.set_icons(&s.tree_icons) {
            self.tree.refresh(self, self.editor.node());
        }

        for (action, _) in config::SHORTCUTS {
            if !EDITOR_ACTIONS.contains(action) {
                let key = s.shortcut(action);
                let keys: &[&str] = if key.is_empty() { &[] } else { &[key] };
                self.app.set_accels_for_action(&format!("win.{action}"), keys);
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

    // ----- autosave -----

    fn cancel_autosave(&self) {
        if let Some((source, _)) = self.pending.take() {
            source.remove();
        }
    }

    /// Notes that the document changed. With autosave on, it is saved once
    /// the changes pause, or after ten seconds of nonstop changes.
    pub fn changed(self: &Rc<Self>) {
        let (on, delay) = {
            // Settings are being changed right now: nothing to schedule.
            let Ok(config) = self.config.try_borrow() else { return };
            (config.settings.autosave, config.settings.autosave_delay_seconds.max(1))
        };
        if !on {
            self.schedule_recovery();
            return;
        }
        let since = match self.pending.take() {
            Some((source, since)) if since.elapsed() < Duration::from_secs(10) => {
                source.remove();
                since
            }
            Some(old) => {
                self.pending.replace(Some(old));
                return;
            }
            None => Instant::now(),
        };
        let app = self.clone();
        let source = glib::timeout_add_local_once(Duration::from_secs(delay.into()), move || {
            app.pending.take();
            app.autosave_now();
        });
        self.pending.replace(Some((source, since)));
    }

    fn report_problems(&self) {
        let problems = std::mem::take(&mut self.config.borrow_mut().problems);
        if !problems.is_empty() {
            dialogs::message(&self.window, "Configuration problem, using defaults", &problems.join("\n"));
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

    pub fn error(&self, title: &str, e: impl std::fmt::Display) {
        dialogs::message(&self.window, title, &e.to_string());
    }

    fn create(self: &Rc<Self>, path: &Path) {
        match Doc::create(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => self.error("Cannot create the document", e),
        }
    }

    pub fn open(self: &Rc<Self>, path: &Path) {
        match Doc::open(path) {
            Ok(doc) => self.set_doc(doc),
            Err(e) => self.error("Cannot open the document", e),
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
        let busy = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .any(|w| w.is_modal() && w.is_visible());
        if busy {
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
        self.ignored.set(now);
        let app = self.clone();
        dialogs::ask(
            &self.window,
            "The file was changed by another program",
            "You also have unsaved changes. Reloading discards yours.",
            &["Keep mine", "Reload"],
            move |answer| {
                if answer == 1 {
                    app.reload();
                }
            },
        );
    }

    fn reload(self: &Rc<Self>) {
        let Some(path) = self.doc.borrow().as_ref().map(|d| d.path().to_path_buf()) else { return };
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
        let select = node.filter(|&n| doc.exists(n)).or_else(|| doc.children(ROOT).first().copied());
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
        if self.doc.borrow().is_none() {
            return;
        }
        self.sync();
        let app = self.clone();
        if what == "export-node" {
            let Some(node) = self.editor.node() else { return };
            let name = self.doc.borrow().as_ref().and_then(|d| {
                let p = d.get(node)?;
                Some(format!("{}.{}", export::file_stem(&p.name), export::extension(p.kind)))
            });
            let Some(name) = name else { return };
            dialogs::save_any(&self.window, &name, move |path| {
                let result = app.doc.borrow_mut().as_mut().map(|d| export::node(d, node, &path));
                if let Some(Err(e)) = result {
                    app.error("Export failed", e);
                }
            });
            return;
        }
        let root = if what == "export-all" { Some(ROOT) } else { self.editor.node() };
        let Some(root) = root else { return };
        dialogs::pick_folder(&self.window, "Export into folder", move |folder| {
            let result = app.doc.borrow_mut().as_mut().map(|d| export::tree(d, root, &folder));
            match result {
                Some(Ok((target, count))) => {
                    dialogs::message(&app.window, "Exported", &format!("{count} files in {}", target.display()))
                }
                Some(Err(e)) => app.error("Export failed", e),
                None => {}
            }
        });
    }

    fn set_doc(self: &Rc<Self>, doc: Doc) {
        self.cancel_autosave();
        self.cancel_recovery();
        self.remember_document();
        let path = std::path::absolute(doc.path()).unwrap_or_else(|_| doc.path().to_path_buf());
        let (expanded, selected) = {
            let mut state = self.state.borrow_mut();
            state.last_document = Some(path.clone());
            let saved = state.documents.get(&path.display().to_string());
            (
                saved.map(|d| d.expanded.iter().copied().collect::<HashSet<_>>()).unwrap_or_default(),
                saved.map_or(ROOT, |d| d.selected),
            )
        };
        self.note_recent(&path);
        self.ignored.set(None);
        self.editor.reset();
        self.find.clear_results();
        let first = if doc.exists(selected) { Some(selected) } else { doc.children(ROOT).first().copied() };
        self.doc.replace(Some(doc));
        self.tree.load(self, expanded, first);
        self.update_title();
        self.offer_recovery();
    }

    fn remember_document(&self) {
        let doc = self.doc.borrow();
        let Some(doc) = doc.as_ref() else { return };
        let path = std::path::absolute(doc.path()).unwrap_or_else(|_| doc.path().to_path_buf());
        let expanded = self.tree.expanded().into_iter().filter(|&id| doc.exists(id)).collect();
        let selected = self.editor.node().unwrap_or(ROOT);
        self.state.borrow_mut().documents.insert(path.display().to_string(), DocState { expanded, selected });
    }

    /// Copies edited text from the editor into the document.
    pub fn sync(&self) {
        if let Some(doc) = self.doc.borrow_mut().as_mut() {
            self.editor.sync(doc);
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.editor.is_modified() || self.doc.borrow().as_ref().is_some_and(Doc::is_dirty)
    }

    /// Saves, then runs `then`. Asks first if the file changed on disk.
    fn save_then(self: &Rc<Self>, force: bool, then: impl Fn(&Rc<App>) + 'static) {
        self.save_boxed(force, Rc::new(then));
    }

    fn save_boxed(self: &Rc<Self>, force: bool, then: Rc<dyn Fn(&Rc<App>)>) {
        self.sync();
        let backups = self.config.borrow().settings.backups;
        let result = match self.doc.borrow_mut().as_mut() {
            Some(doc) => doc.save(backups, force),
            None => Ok(()),
        };
        match result {
            Ok(()) => {
                self.editor.set_saved();
                if force {
                    // Show what the other program added.
                    self.reload();
                }
                self.update_title();
                then(self);
            }
            Err(Error::ChangedOnDisk) => {
                let app = self.clone();
                dialogs::ask(
                    &self.window,
                    "The file was changed by another program",
                    "Saving overwrites the nodes you changed and the tree order.",
                    &["Cancel", "Overwrite"],
                    move |answer| {
                        if answer == 1 {
                            app.save_boxed(true, then.clone());
                        }
                    },
                );
            }
            Err(e) => self.error("Cannot save", e),
        }
    }

    fn autosave_now(self: &Rc<Self>) {
        // An outside change needs a decision, so leave that to a manual save.
        // The status bar says so meanwhile.
        let blocked = self.doc.borrow().as_ref().is_none_or(Doc::changed_on_disk);
        if !blocked && self.is_dirty() {
            self.sync();
            let backups = self.config.borrow().settings.backups;
            let result = self.doc.borrow_mut().as_mut().map_or(Ok(()), |d| d.save(backups, false));
            match result {
                Ok(()) => {
                    self.editor.set_saved();
                    self.autosave_failed.set(false);
                }
                Err(e) => {
                    if !self.autosave_failed.replace(true) {
                        self.error("Autosave failed", e);
                    }
                }
            }
        }
        self.update_title();
    }

    /// Runs `then` once unsaved changes are saved or given up.
    fn leave_document(self: &Rc<Self>, then: impl Fn(&Rc<App>) + 'static) {
        if !self.is_dirty() {
            // Edits that were undone may have left a recovery file.
            self.discard_recovery();
            then(self);
        } else if self.config.borrow().settings.autosave {
            self.save_then(false, then);
        } else {
            let app = self.clone();
            let then = Rc::new(then);
            dialogs::ask(
                &self.window,
                "Save changes?",
                "The document has unsaved changes.",
                &["Cancel", "Discard", "Save"],
                move |answer| {
                    let then = then.clone();
                    match answer {
                        1 => {
                            app.discard_recovery();
                            then(&app);
                        }
                        2 => app.save_then(false, move |a| then(a)),
                        _ => {}
                    }
                },
            );
        }
    }

    fn quit(self: &Rc<Self>) {
        self.leave_document(|app| {
            app.remember_document();
            {
                let mut state = app.state.borrow_mut();
                state.maximized = app.window.is_maximized();
                if !state.maximized {
                    (state.width, state.height) = app.window.default_size();
                }
                state.tree_visible = app.tree.scroll.is_visible();
                if state.tree_visible {
                    state.pane = app.paned.position();
                }
                if let Err(e) = config::save_state(&state) {
                    eprintln!("cannot save window state: {e}");
                }
            }
            app.closing.set(true);
            app.window.close();
        });
    }

    // ----- display -----

    pub fn update_title(&self) {
        let doc = self.doc.borrow();
        let mark = if self.editor.is_modified() || doc.as_ref().is_some_and(Doc::is_dirty) { "*" } else { "" };
        match doc.as_ref() {
            Some(d) => {
                let path = std::path::absolute(d.path()).unwrap_or_else(|_| d.path().to_path_buf());
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let folder = path.parent().map(short_path).unwrap_or_default();
                self.window.set_title(Some(&format!("{mark}{name} ({folder}) — cherrust {VERSION}")));
                let node = self.editor.node();
                self.status_left.set_text(&node.map(|n| d.breadcrumb(n)).unwrap_or_default());
            }
            None => {
                self.window.set_title(Some(&format!("cherrust {VERSION}")));
                self.status_left.set_text("No document: use File → New or Open");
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
        let Some(c) = doc.as_ref().and_then(|d| d.get(node)) else { return };
        let (line, column) = self.editor.position();
        let ro = if c.read_only { "  read only" } else { "" };
        let outside = self.watcher.borrow().is_some() && doc.as_ref().is_some_and(Doc::changed_on_disk);
        let saved = if outside {
            "file changed on disk"
        } else if self.window.title().is_some_and(|t| t.starts_with('*')) {
            "modified"
        } else {
            "saved"
        };
        self.status_right.set_text(&format!("{}{ro}  Ln {line}, Col {column}  {saved}", c.kind.as_str()));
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
            let action = gio::SimpleAction::new(name, None);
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
        if self.doc.borrow().is_none() {
            return;
        }
        let selected = self.editor.node();
        let kind = selected
            .and_then(|n| self.doc.borrow().as_ref().and_then(|d| d.get(n).map(|p| p.kind)))
            .unwrap_or(Kind::Text);
        let app = self.clone();
        let blank = Props { kind, ..Default::default() };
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
        let Some(node) = self.editor.node() else { return };
        let Some(current) = self.doc.borrow().as_ref().and_then(|d| d.get(node).cloned()) else { return };
        let app = self.clone();
        dialogs::properties(&self.window, "Node properties", &current, move |p| {
            app.edit_tree(|doc| {
                doc.set_props(node, p.clone());
                Ok(Some(node))
            });
            app.show_node(Some(node));
        });
    }

    /// Moves the node to the trash, from where it can be restored.
    fn delete_node(self: &Rc<Self>) {
        let Some(node) = self.editor.node() else { return };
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
        let Some(node) = self.editor.node() else { return };
        self.edit_tree(|doc| {
            step(doc, node);
            Ok(Some(node))
        });
    }

    fn run_action(self: &Rc<Self>, name: &str) {
        match name {
            "new" => self.leave_document(|app| {
                let app2 = app.clone();
                dialogs::save_file(&app.window, None, "notes.crb", move |path| app2.create(&path));
            }),
            "open" => self.leave_document(|app| {
                let app2 = app.clone();
                dialogs::open_file(&app.window, move |path| app2.open(&path));
            }),
            "save" => self.save_then(false, |_| {}),
            "save-as" => {
                let Some(path) = self.doc.borrow().as_ref().map(|d| d.path().to_path_buf()) else { return };
                let app = self.clone();
                let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                dialogs::save_file(&self.window, path.parent(), &file, move |target| {
                    app.sync();
                    let result = app.doc.borrow_mut().as_mut().map(|d| d.save_as(&target));
                    match result {
                        Some(Err(e)) => app.error("Cannot save", e),
                        _ => {
                            app.editor.set_saved();
                            let target = std::path::absolute(&target).unwrap_or(target);
                            app.note_recent(&target);
                            app.state.borrow_mut().last_document = Some(target);
                            app.update_title();
                        }
                    }
                });
            }
            "quit" => self.quit(),
            "export-node" | "export-subtree" | "export-all" => self.export(name),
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
                let Some(node) = self.editor.node() else { return };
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
            "toggle-tree" => self.tree.scroll.set_visible(!self.tree.scroll.is_visible()),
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
            "icons-stars" => self.change_settings(|s| s.tree_icons = "stars".into()),
            "icons-type" => self.change_settings(|s| s.tree_icons = "type".into()),
            "icons-none" => self.change_settings(|s| s.tree_icons = "none".into()),
            "zoom-in" => self.change_settings(|s| s.editor_font_size = (s.editor_font_size + 1).min(72)),
            "zoom-out" => self.change_settings(|s| s.editor_font_size = s.editor_font_size.saturating_sub(1).max(6)),
            "zoom-reset" => self.change_settings(|s| s.editor_font_size = config::Settings::default().editor_font_size),
            "open-config" => {
                let uri = gio::File::for_path(config::config_dir()).uri();
                if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
                    self.error("Cannot open the settings folder", e);
                }
            }
            "about" => dialogs::about(&self.window),
            _ => unreachable!("action {name}"),
        }
    }
}

/// The path with the home folder written as `~`.
fn short_path(path: &Path) -> String {
    match path.strip_prefix(glib::home_dir()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
