//! Tests of the whole window, drawn into memory: no display is needed.

use super::files::Pick;
use super::*;
use eframe::egui::{Event, Key, Modifiers, RawInput, Rect, pos2};
use std::fs;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Ctrl, as Linux reports it.
const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};

/// An app with its own empty folder. Its settings and state are there, too.
struct Window {
    app: App,
    folder: PathBuf,
    time: f64,
    /// Until the next frame.
    delay: Duration,
    /// The settings folder is one for the whole process.
    _alone: MutexGuard<'static, ()>,
}

impl Window {
    fn new(name: &str) -> Window {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let base = std::env::temp_dir().join(format!("cherrust-ui-{}", std::process::id()));
        // SAFETY: always the same values, and other tests do not use them.
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", base.join("config"));
            std::env::set_var("XDG_STATE_HOME", base.join("state"));
        }
        let _ = fs::remove_dir_all(&base);
        let folder = base.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(config::config_dir()).unwrap();
        // "auto" would ask the desktop.
        let settings = r#"{"theme": "dark"}"#;
        fs::write(config::config_dir().join("settings.json"), settings).unwrap();
        let config = Config::load();
        let fonts = theme::load_fonts(&config.settings);
        let mut window = Window {
            app: App::new(&Context::default(), config, fonts),
            folder,
            time: 0.0,
            delay: Duration::ZERO,
            _alone: alone,
        };
        window.frame(Vec::new());
        window
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        let ctx = self.app.ctx.clone();
        let mut output = ctx.run_ui(input, |ui| {
            self.app.tick(&ctx);
            self.app.draw(ui);
        });
        self.delay = output.viewport_output[&eframe::egui::ViewportId::ROOT].repaint_delay;
        // Nothing is painted.
        output.textures_delta.clear();
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
    }

    fn event(&mut self, event: Event) {
        self.frame(vec![event]);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.event(Event::Text(text.into()));
    }

    fn press_with(&mut self, modifiers: Modifiers, key: Key) {
        self.event(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
    }

    fn press(&mut self, key: Key) {
        self.press_with(Modifiers::NONE, key);
    }

    /// A new document with these notes, the last one shown.
    fn document(&mut self, name: &str, notes: &[&str]) -> (PathBuf, Vec<i64>) {
        let path = self.folder.join(name);
        self.app.create(&path);
        let mut ids = Vec::new();
        for name in notes {
            self.app.edit_tree(|doc| {
                ids.push(doc.add_child(ROOT, name, Kind::Text));
                Ok(ids.last().copied())
            });
        }
        self.app.focus_note();
        self.settle();
        (path, ids)
    }

    fn run(&mut self, action: &str) {
        self.app.run(action);
        self.settle();
    }

    fn text(&self) -> &str {
        self.app.editor.text()
    }

    fn in_text(&self) -> bool {
        self.app.editor.has_focus(&self.app.ctx)
    }

    fn in_tree(&self) -> bool {
        self.app.ctx.memory(|m| m.has_focus(tree::id()))
    }

    fn asks(&self) -> Option<&str> {
        match self.app.dialogs.front()? {
            Dialog::Question { title, .. } => Some(title),
            _ => None,
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Some(base) = self.folder.parent() {
            let _ = fs::remove_dir_all(base);
        }
    }
}

#[test]
fn typed_text_is_saved() {
    let mut w = Window::new("save");
    let (path, ids) = w.document("a.crb", &["one"]);
    w.type_text("hello");
    assert_eq!(w.text(), "hello");
    assert!(w.app.title.starts_with('*'));
    w.press_with(CTRL, Key::S);
    assert!(!w.app.title.starts_with('*'));
    assert_eq!(Doc::open(&path).unwrap().body(ids[0]).unwrap(), "hello");
}

#[test]
fn undo_takes_back_one_word() {
    let mut w = Window::new("undo");
    w.document("a.crb", &["one"]);
    for c in ["o", "n", "e", " ", "t", "w", "o"] {
        w.type_text(c);
    }
    w.press_with(CTRL, Key::Z);
    assert_eq!(w.text(), "one ");
    w.press_with(CTRL | Modifiers::SHIFT, Key::Z);
    assert_eq!(w.text(), "one two");
}

#[test]
fn autosave_saves_after_a_pause() {
    let mut w = Window::new("autosave");
    let (path, ids) = w.document("a.crb", &["one"]);
    w.run("toggle-autosave");
    w.type_text("hello");
    assert!(w.app.dirty);
    let (due, since) = w.app.autosave.unwrap();
    assert!(due > Instant::now());
    w.app.autosave = Some((Instant::now(), since));
    w.settle();
    assert!(!w.app.dirty);
    assert_eq!(Doc::open(&path).unwrap().body(ids[0]).unwrap(), "hello");
}

#[test]
fn each_document_remembers_its_note() {
    let mut w = Window::new("remember");
    let (first, ids) = w.document("a.crb", &["one", "two", "three"]);
    w.app.select(ids[1]);
    w.run("save");
    w.document("b.crb", &[]);
    assert_eq!(w.app.editor.node(), None);
    w.app.open(&first);
    assert_eq!(w.app.editor.node(), Some(ids[1]));
}

#[test]
fn replacing_works_with_any_characters() {
    let mut w = Window::new("replace");
    w.document("a.crb", &["one"]);
    w.type_text("żółć ab, € ab");
    find::tests::replace_all(&mut w.app, "(a)(b)", "$2€$1", true);
    w.settle();
    assert_eq!(w.text(), "żółć b€a, € b€a");
    w.run("undo");
    assert_eq!(w.text(), "żółć ab, € ab");
}

#[test]
fn replacing_works_from_the_keyboard() {
    let mut w = Window::new("replace-keys");
    w.document("a.crb", &["one"]);
    w.type_text("foo and foo");
    w.run("replace");
    w.type_text("foo");
    w.press(Key::Tab);
    w.type_text("bar");
    // The first selects a match, the others replace.
    for _ in 0..3 {
        w.press(Key::Enter);
    }
    assert_eq!(w.text(), "bar and bar");
}

/// egui forgets the selection of a text field without the focus.
#[test]
fn the_selection_stays_while_the_focus_is_elsewhere() {
    let mut w = Window::new("selection");
    w.document("a.crb", &["one"]);
    w.type_text("foo and foo, foo");
    let ctx = w.app.ctx.clone();
    w.app.editor.select(&ctx, 8..11);
    w.settle();
    w.run("find");
    assert!(!w.in_text());
    assert_eq!(w.app.editor.selection(&ctx), 8..11);
    w.run("find-previous");
    assert_eq!(w.app.editor.selection(&ctx), 0..3);
    w.press(Key::Escape);
    assert!(w.in_text());
    w.type_text("bar");
    assert_eq!(w.text(), "bar and foo, foo");
}

#[test]
fn enter_continues_a_list_but_not_while_composing() {
    let mut w = Window::new("lists");
    w.document("a.crb", &["one"]);
    w.type_text("- milk");
    // Enter commits what is being composed, and arrives together with it.
    w.frame(vec![
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
        Event::Ime(eframe::egui::ImeEvent::Commit("か".into())),
    ]);
    w.settle();
    assert!(!w.text().contains("\n- "), "{:?}", w.text());
    let (_, _) = w.document("b.crb", &["one"]);
    w.app.dialogs.clear();
    w.type_text("- milk");
    w.press(Key::Enter);
    assert_eq!(w.text(), "- milk\n- ");
}

#[test]
fn the_menu_shows_what_is_on() {
    let mut w = Window::new("toggles");
    let wrap = w.app.toggle_state("toggle-wrap").unwrap();
    w.run("toggle-wrap");
    assert_eq!(w.app.toggle_state("toggle-wrap"), Some(!wrap));
    w.run("theme-light");
    assert_eq!(w.app.toggle_state("theme-light"), Some(true));
    assert_eq!(w.app.toggle_state("theme-dark"), Some(false));
    let tree = w.app.toggle_state("toggle-tree").unwrap();
    w.run("toggle-tree");
    assert_eq!(w.app.toggle_state("toggle-tree"), Some(!tree));
    assert_eq!(w.app.toggle_state("save"), None);
}

#[test]
fn changes_are_protected_again_when_the_document_stays_open() {
    let mut w = Window::new("protect");
    let (path, _) = w.document("a.crb", &["one"]);
    w.app.discard_recovery();
    assert!(w.app.recovery_due.is_none());
    w.app.open(&path.with_file_name("missing.crb"));
    assert!(w.app.recovery_due.is_some());
}

#[test]
fn set_aside_changes_become_new_notes() {
    let mut w = Window::new("import");
    let (path, _) = w.document("a.crb", &["one"]);
    w.run("save");
    let mut lost = Doc::open(&path).unwrap();
    let id = lost.add_child(ROOT, "lost", Kind::Text);
    lost.set_body(id, "lost text".into());
    lost.write_recovery().unwrap();
    w.app.import_recovery(&lost.recovery_path());
    let parent = w.app.editor.node().unwrap();
    let note = w.app.doc.as_ref().unwrap().children(parent)[0];
    w.app.select(note);
    assert_eq!(w.text(), "lost text");
    assert!(w.app.title.starts_with('*'));
}

#[test]
fn enter_in_the_trash_restores_the_note() {
    let mut w = Window::new("trash");
    let (_, ids) = w.document("a.crb", &["one", "two"]);
    w.app.delete_node();
    assert_eq!(w.app.editor.node(), Some(ids[0]));
    w.run("trash");
    w.press(Key::Enter);
    assert_eq!(w.app.editor.node(), Some(ids[1]));
    assert!(w.app.doc.as_ref().unwrap().trash().is_empty());
}

#[test]
fn opening_a_document_focuses_the_text_or_the_empty_tree() {
    let mut w = Window::new("focus-open");
    let (path, _) = w.document("a.crb", &[]);
    assert!(w.in_tree());
    w.document("a.crb", &["one"]);
    w.run("save");
    w.app.tree.focus = true;
    w.settle();
    assert!(w.in_tree());
    w.app.open(&path);
    w.settle();
    assert!(w.in_text());
}

#[test]
fn node_properties_return_the_focus_to_where_it_was() {
    let mut w = Window::new("focus-properties");
    w.document("a.crb", &["one", "two"]);
    for from_tree in [true, false] {
        for key in [Key::Enter, Key::Escape] {
            if from_tree {
                w.app.tree.focus = true;
            } else {
                w.app.editor.focus = true;
            }
            w.settle();
            w.run("node-properties");
            assert!(w.app.is_asking());
            w.press(key);
            assert!(!w.app.is_asking());
            assert_eq!(
                (w.in_tree(), w.in_text()),
                (from_tree, !from_tree),
                "{key:?}"
            );
        }
    }
}

#[test]
fn enter_presses_the_focused_button_or_else_the_default() {
    let mut w = Window::new("buttons");
    w.document("a.crb", &["one"]);
    w.app.dialogs.clear();
    let ask = |w: &mut Window| {
        w.app.ask(
            "Which?",
            "",
            vec![("Cancel", Answer::Nothing), ("Empty", Answer::EmptyTrash)],
            0,
        );
        w.app.delete_node();
        w.settle();
    };
    let trashed = |w: &Window| w.app.doc.as_ref().unwrap().trash().len();
    ask(&mut w);
    w.press(Key::Enter);
    assert_eq!((w.asks(), trashed(&w)), (None, 1));
    w.app
        .edit_tree(|d| Ok(Some(d.add_child(ROOT, "two", Kind::Text))));
    ask(&mut w);
    // The buttons are laid out from the right, so the last one comes first.
    w.press(Key::Tab);
    w.press(Key::Enter);
    assert_eq!((w.asks(), trashed(&w)), (None, 0));
}

#[test]
fn a_click_on_the_toolbar_or_escape_keeps_the_focus() {
    let mut w = Window::new("focus-kept");
    w.document("a.crb", &["one"]);
    w.app.config.settings.close_on_escape = false;
    let click = |w: &mut Window| {
        // Between the buttons and the autosave check box.
        let pos = pos2(700.0, 42.0);
        w.event(Event::PointerMoved(pos));
        for pressed in [true, false] {
            w.event(Event::PointerButton {
                pos,
                button: eframe::egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    };
    for from_tree in [false, true] {
        if from_tree {
            w.app.tree.focus = true;
            w.settle();
        }
        click(&mut w);
        assert_eq!((w.in_tree(), w.in_text()), (from_tree, !from_tree));
        w.press(Key::Escape);
        assert_eq!((w.in_tree(), w.in_text()), (from_tree, !from_tree));
    }
}

/// An idle window must not draw all the time.
#[test]
fn nothing_is_drawn_without_a_reason() {
    let mut w = Window::new("idle");
    let rests = |w: &mut Window| {
        // Short animations may end first. The cursor blinks later.
        for _ in 0..20 {
            w.frame(Vec::new());
        }
        !w.delay.is_zero()
    };
    w.app.config.settings.watch_file = false;
    assert!(rests(&mut w), "no document");
    w.document("a.crb", &[]);
    assert!(rests(&mut w), "no notes");
    w.run("toggle-tree");
    assert!(rests(&mut w), "no tree either");
    w.document("b.crb", &["one"]);
    assert!(rests(&mut w), "a note");
    w.app.message("Hello", "");
    w.app.editor.focus = true;
    assert!(rests(&mut w), "a dialog");
}

#[test]
fn a_tab_is_as_wide_as_the_setting_says() {
    let mut w = Window::new("tabs");
    for tab_width in [2, 8] {
        w.app.change_settings(|s| s.tab_width = tab_width);
        w.settle();
        let font = theme::editor_font(&w.app.config.settings);
        let width = |text: &str| {
            let color = eframe::egui::Color32::WHITE;
            let text = text.to_string();
            let galley = |f: &mut eframe::egui::epaint::text::FontsView<'_>| {
                f.layout_no_wrap(text, font.clone(), color).size().x
            };
            w.app.ctx.fonts_mut(galley)
        };
        let spaces = " ".repeat(tab_width as usize);
        assert!((width("\tx") - width(&format!("{spaces}x"))).abs() < 1.0);
    }
}

#[test]
fn escape_asks_about_unsaved_changes() {
    let mut w = Window::new("escape");
    w.document("a.crb", &["one"]);
    w.press(Key::Escape);
    assert_eq!(w.asks(), Some("Save changes?"));
    w.press(Key::Escape);
    assert_eq!(w.asks(), None);
    assert!(!w.app.closing);
    w.press(Key::Escape);
    w.press(Key::Enter);
    assert!(w.app.closing && !w.app.dirty);
}

#[test]
fn outside_changes_wait_until_the_window_is_back() {
    let mut w = Window::new("hidden");
    let (path, ids) = w.document("a.crb", &["one"]);
    w.run("save");
    w.type_text("mine");
    let mut other = Doc::open(&path).unwrap();
    other.set_body(ids[0], "theirs, and longer".into());
    other.save(0, false).unwrap();
    w.app.in_tray = true;
    for _ in 0..3 {
        w.app.check_disk();
    }
    assert_eq!(w.asks(), None);
    w.app.show_window();
    w.app.check_disk();
    assert_eq!(w.asks(), Some("The file was changed by another program"));
    w.settle();
    w.press(Key::Enter);
    assert_eq!(w.text(), "mine");
}

/// A window without a tray icon must not stay hidden.
#[test]
fn the_window_comes_back_without_a_tray() {
    let mut w = Window::new("no-tray");
    w.app.in_tray = true;
    w.settle();
    assert!(!w.app.in_tray);
}

/// A note's text goes to a file, but never over the notes themselves.
#[test]
fn an_export_does_not_replace_the_open_document() {
    let mut w = Window::new("export-own");
    let (path, ids) = w.document("a.crb", &["one"]);
    w.type_text("hello");
    w.run("save");
    let link = w.folder.join("link.txt");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    for target in [&path, &link] {
        w.app.picked(Pick::ExportNode(ids[0]), target.clone());
        assert_eq!(w.asks(), Some("Export failed"));
        w.app.dialogs.clear();
    }
    assert_eq!(Doc::open(&path).unwrap().body(ids[0]).unwrap(), "hello");
    let other = w.folder.join("one.txt");
    w.app.picked(Pick::ExportNode(ids[0]), other.clone());
    assert_eq!(w.asks(), None);
    assert_eq!(fs::read_to_string(other).unwrap(), "hello");
}

#[test]
fn a_deleted_file_is_noticed_without_changes() {
    let mut w = Window::new("gone");
    let (path, _) = w.document("a.crb", &["one"]);
    w.run("save");
    fs::remove_file(&path).unwrap();
    w.run("save");
    assert_eq!(w.asks(), Some("The document file is gone"));
    w.app.dialogs.clear();
    w.run("quit");
    assert_eq!(w.asks(), Some("The document file is gone"));
    assert!(!w.app.closing);
    // There is a way out, too.
    w.app.answer(Answer::Discard(Then::Quit));
    assert!(w.app.closing);
}

#[test]
fn an_empty_document_without_a_file_does_not_ask() {
    let mut w = Window::new("gone-empty");
    let (path, _) = w.document("a.crb", &[]);
    fs::remove_file(&path).unwrap();
    w.run("quit");
    assert!(w.app.closing);
}

#[test]
fn a_failing_recovery_file_is_shown_and_tried_again() {
    let mut w = Window::new("recovery-fails");
    let (path, _) = w.document("a.crb", &["one"]);
    w.run("save");
    // Not by permissions, which do not stop root.
    let blocker = path.with_file_name("a.crb.recovery.new");
    fs::create_dir(&blocker).unwrap();
    w.type_text("hello");
    w.app.recovery_due = Some(Instant::now());
    w.settle();
    assert!(w.app.status().ends_with("no crash protection"));
    assert!(w.app.recovery_due.is_some(), "tries again");
    fs::remove_dir(&blocker).unwrap();
    w.app.recovery_due = Some(Instant::now());
    w.settle();
    assert!(w.app.status().ends_with("modified"));
    assert!(w.app.doc.as_ref().unwrap().recovery_path().exists());
}

#[test]
fn a_long_autosave_delay_is_bridged_by_the_recovery_file() {
    let mut w = Window::new("slow-autosave");
    w.document("a.crb", &["one"]);
    w.run("toggle-autosave");
    w.run("save");
    w.app.recovery_due = None;
    w.type_text("a");
    assert!(w.app.autosave.is_some() && w.app.recovery_due.is_none());
    w.app.config.settings.autosave_delay_seconds = 300;
    w.type_text("b");
    assert!(w.app.autosave.is_some() && w.app.recovery_due.is_some());
}

#[test]
fn settings_stay_a_link_and_damaged_state_is_kept() {
    let mut w = Window::new("links");
    let settings = config::config_dir().join("settings.json");
    let real = w.folder.join("dotfile.json");
    fs::rename(&settings, &real).unwrap();
    std::os::unix::fs::symlink(&real, &settings).unwrap();
    let wrap = w.app.config.settings.line_wrap;
    w.run("toggle-wrap");
    assert!(fs::symlink_metadata(&settings).unwrap().is_symlink());
    let text = fs::read_to_string(&real).unwrap();
    assert!(text.contains(&format!("\"line_wrap\": {}", !wrap)));

    let state = config::state_dir().join("state.json");
    fs::create_dir_all(config::state_dir()).unwrap();
    fs::write(&state, "{oops").unwrap();
    w.app.remember_window();
    let kept = fs::read_to_string(state.with_extension("json.broken")).unwrap();
    assert_eq!(kept, "{oops");
    assert!(fs::read_to_string(&state).unwrap().contains("width"));
}

#[test]
fn documents_with_any_name_are_remembered() {
    use std::os::unix::ffi::OsStringExt;
    let mut w = Window::new("odd-name");
    let name = std::ffi::OsString::from_vec(b"a\xff.crb".to_vec());
    let path = w.folder.join(name);
    w.app.create(&path);
    w.app
        .edit_tree(|d| Ok(Some(d.add_child(ROOT, "one", Kind::Text))));
    w.run("save");
    w.app.tree_visible = false;
    w.app.finish(Then::Quit);
    let state = config::load_state();
    assert!(!state.tree_visible);
    assert_eq!(state.last_document.map(PathBuf::from), Some(path.clone()));
    assert_eq!(config::recent(), std::slice::from_ref(&path));
    w.app.doc = None;
    w.app.start(None);
    assert_eq!(w.app.doc.as_ref().unwrap().path(), path);
}

#[test]
fn a_wrong_shortcut_is_reported_once() {
    let mut w = Window::new("wrong-key");
    let json = r#"{"theme": "dark", "shortcuts": {"save": "Ctrl+Nothing"}}"#;
    fs::write(config::config_dir().join("settings.json"), json).unwrap();
    w.run("toggle-wrap");
    assert_eq!(
        w.asks(),
        Some("Configuration problem, using defaults"),
        "reported"
    );
    assert_eq!(w.app.key_label("save"), "Ctrl+S");
    w.app.dialogs.clear();
    w.run("toggle-wrap");
    assert_eq!(w.asks(), None);
}

#[test]
fn long_notes_keep_fewer_undo_steps() {
    let mut w = Window::new("undo-size");
    w.document("a.crb", &["one"]);
    let ctx = w.app.ctx.clone();
    let steps = |w: &mut Window| {
        let mut n = 0;
        while n < 200 && w.app.editor.step_history(&ctx, false) {
            n += 1;
        }
        n
    };
    let type_steps = |w: &mut Window, start: &str| {
        for i in 0..150 {
            let text = format!("{start}{i}");
            w.app.editor.replace_text(&ctx, text, 0..0);
        }
    };
    type_steps(&mut w, "short ");
    assert!(steps(&mut w) >= 90);
    type_steps(&mut w, &"long ".repeat(200_000));
    let n = steps(&mut w);
    assert!((15..=20).contains(&n), "{n} steps of 1 MB");
}

/// Making a note long must not lose the way back.
#[test]
fn a_big_paste_can_be_undone() {
    let mut w = Window::new("undo-paste");
    w.document("a.crb", &["one"]);
    let ctx = w.app.ctx.clone();
    w.type_text("before ");
    w.event(Event::Paste("x".repeat(3_000_000)));
    assert!(w.text().len() > 3_000_000);
    w.app.editor.step_history(&ctx, false);
    assert_eq!(w.text(), "before ");
    w.app.editor.step_history(&ctx, true);
    assert!(w.text().len() > 3_000_000);
}
