//! Tests of the real window, which is never shown. They need a display, for
//! example `xvfb-run cargo test`, and are skipped without one.

use super::*;
use std::fs;
use std::panic::UnwindSafe;
use std::sync::Once;
use std::time::{Duration, Instant};

/// Runs `test` with a new app and an empty folder, on the thread GTK uses.
fn with_app(name: &str, test: impl FnOnce(Rc<App>, PathBuf) + Send + UnwindSafe + 'static) {
    if ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .all(|v| std::env::var_os(v).is_none())
    {
        eprintln!("skipped: no display");
        return;
    }
    let base = std::env::temp_dir().join(format!("cherrust-ui-{}", std::process::id()));
    let folder = base.join(name);
    fs::create_dir_all(&folder).unwrap();
    static ENVIRONMENT: Once = Once::new();
    ENVIRONMENT.call_once(|| {
        // SAFETY: before GTK starts, and other tests here do not use the environment.
        unsafe {
            std::env::set_var("XDG_CONFIG_HOME", base.join("config"));
            std::env::set_var("XDG_STATE_HOME", base.join("state"));
            std::env::set_var("GSK_RENDERER", "cairo");
        }
    });
    // Apps with the same id would clash on the session bus.
    let id = format!("{APP_ID}.test.{name}");
    gtk::test_synced(move || {
        let app = gtk::Application::builder()
            .application_id(&id)
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let app = App::new(&app);
        app.apply_settings();
        test(app.clone(), folder);
        app.doc.take();
        app.window.destroy();
    });
}

fn settle() {
    let context = glib::MainContext::default();
    while context.pending() {
        context.iteration(false);
    }
}

fn text(app: &App) -> String {
    let buffer = app.editor.view.buffer();
    let (a, b) = buffer.bounds();
    buffer.text(&a, &b, true).into()
}

fn title(app: &App) -> String {
    app.window.title().unwrap_or_default().into()
}

/// A new document with these notes, the last one shown.
fn document(app: &Rc<App>, path: &Path, notes: &[&str]) -> Vec<i64> {
    app.create(path);
    let mut ids = Vec::new();
    for name in notes {
        app.edit_tree(|doc| {
            ids.push(doc.add_child(ROOT, name, Kind::Text));
            Ok(ids.last().copied())
        });
    }
    ids
}

#[test]
fn typed_text_is_saved() {
    with_app("save", |app, folder| {
        let path = folder.join("a.crb");
        let ids = document(&app, &path, &["one"]);
        app.editor.view.buffer().set_text("hello");
        settle();
        assert!(title(&app).starts_with('*'));
        app.run_action("save");
        settle();
        assert!(!title(&app).starts_with('*'));
        assert_eq!(Doc::open(&path).unwrap().body(ids[0]).unwrap(), "hello");
    });
}

#[test]
fn each_document_remembers_its_note() {
    with_app("remember", |app, folder| {
        let first = folder.join("a.crb");
        let ids = document(&app, &first, &["one", "two", "three"]);
        app.tree.select(&app, ids[1]);
        app.run_action("save");
        app.create(&folder.join("b.crb"));
        assert_eq!(app.editor.node(), None);
        app.open(&first);
        assert_eq!(app.editor.node(), Some(ids[1]));
    });
}

#[test]
fn replacing_works_with_any_characters() {
    with_app("replace", |app, folder| {
        document(&app, &folder.join("a.crb"), &["one"]);
        app.editor.view.buffer().set_text("żółć ab, € ab");
        find::tests::replace_all(&app, "(a)(b)", "$2€$1", true);
        assert_eq!(text(&app), "żółć b€a, € b€a");
        app.editor.undo();
        assert_eq!(text(&app), "żółć ab, € ab");
    });
}

#[test]
fn enter_continues_a_list_but_not_while_composing() {
    with_app("lists", |app, folder| {
        document(&app, &folder.join("a.crb"), &["one"]);
        let buffer = app.editor.view.buffer();
        buffer.set_text("- milk");
        buffer.place_cursor(&buffer.end_iter());
        let view = &app.editor.view;
        view.emit_by_name::<()>("preedit-changed", &[&"か"]);
        assert!(!app.editor.enter_in_list());
        view.emit_by_name::<()>("preedit-changed", &[&""]);
        assert!(app.editor.enter_in_list());
        assert_eq!(text(&app), "- milk\n- ");
    });
}

#[test]
fn the_menu_shows_what_is_on() {
    with_app("toggles", |app, _| {
        let on = |name: &str| app.window.action_state(name).and_then(|v| v.get::<bool>());
        for (name, _) in config::SHORTCUTS {
            assert_eq!(on(name).is_some(), TOGGLES.contains(name), "{name}");
        }
        let wrap = on("toggle-wrap").unwrap();
        app.run_action("toggle-wrap");
        assert_eq!(on("toggle-wrap"), Some(!wrap));
        app.run_action("toggle-wrap");
        app.run_action("theme-light");
        assert_eq!(
            (on("theme-light"), on("theme-dark")),
            (Some(true), Some(false))
        );
        let tree = on("toggle-tree").unwrap();
        app.run_action("toggle-tree");
        assert_eq!(on("toggle-tree"), Some(!tree));
    });
}

#[test]
fn changes_are_protected_again_when_the_document_stays_open() {
    with_app("protect", |app, folder| {
        document(&app, &folder.join("a.crb"), &["one"]);
        app.discard_recovery();
        assert!(app.recovery.borrow().is_none());
        app.keep_protected();
        assert!(app.recovery.borrow().is_some());
        app.cancel_recovery();
    });
}

#[test]
fn set_aside_changes_become_new_notes() {
    with_app("import", |app, folder| {
        let path = folder.join("a.crb");
        document(&app, &path, &["one"]);
        app.run_action("save");
        let mut lost = Doc::open(&path).unwrap();
        let id = lost.add_child(ROOT, "lost", Kind::Text);
        lost.set_body(id, "lost text".into());
        lost.write_recovery().unwrap();
        let file = lost.recovery_path();
        app.import_recovery(&file);
        let parent = app.editor.node().unwrap();
        let notes = app.with_doc(|d| d.children(parent).to_vec()).unwrap();
        app.tree.select(&app, notes[0]);
        assert_eq!(text(&app), "lost text");
        assert!(title(&app).starts_with('*'));
    });
}

#[test]
fn enter_in_the_trash_restores_the_note() {
    with_app("trash", |app, folder| {
        let ids = document(&app, &folder.join("a.crb"), &["one", "two"]);
        app.delete_node();
        assert_eq!(app.editor.node(), Some(ids[0]));
        app.run_action("trash");
        settle();
        let window = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.title().as_deref() == Some("Trash"))
            .unwrap();
        // The first row has the focus, and this is what Enter does there.
        let row = gtk::prelude::GtkWindowExt::focus(&window).unwrap();
        row.activate_action("list.activate-item", Some(&0u32.to_variant()))
            .unwrap();
        settle();
        assert_eq!(app.editor.node(), Some(ids[1]));
        assert!(app.with_doc(|d| d.trash().is_empty()).unwrap());
    });
}

/// Whether the keyboard focus of the main window is in `widget`.
fn focus_in(app: &App, widget: &impl IsA<gtk::Widget>) -> bool {
    gtk::prelude::GtkWindowExt::focus(&app.window)
        .is_some_and(|w| &w == widget.upcast_ref() || w.is_ancestor(widget))
}

#[test]
fn opening_a_document_focuses_the_text_or_the_empty_tree() {
    with_app("focus-open", |app, folder| {
        app.window.present();
        settle();
        let path = folder.join("a.crb");
        app.create(&path);
        settle();
        assert!(focus_in(&app, &app.tree.scroll));
        document(&app, &path, &["one"]);
        app.run_action("save");
        app.tree.focus();
        app.open(&path);
        settle();
        assert!(focus_in(&app, &app.editor.view));
    });
}

#[test]
fn node_properties_return_the_focus_to_where_it_was() {
    with_app("focus-properties", |app, folder| {
        document(&app, &folder.join("a.crb"), &["one", "two"]);
        app.window.present();
        settle();
        for from_tree in [true, false] {
            if from_tree {
                app.tree.focus();
            } else {
                app.editor.view.grab_focus();
            }
            app.run_action("node-properties");
            settle();
            let window = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.title().as_deref() == Some("Node properties"))
                .unwrap();
            window.default_widget().unwrap().activate();
            // A button acts a moment after it is activated.
            let end = Instant::now() + Duration::from_millis(600);
            while Instant::now() < end {
                settle();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!window.is_visible());
            assert_eq!(focus_in(&app, &app.tree.scroll), from_tree);
            assert_eq!(focus_in(&app, &app.editor.view), !from_tree);
        }
    });
}
