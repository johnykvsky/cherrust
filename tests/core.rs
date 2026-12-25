use cherrust::core::doc::{Doc, Error, Found, Kind, Props, ROOT};
use cherrust::core::{export, search};
use std::path::{Path, PathBuf};
use std::{fs, process};

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cherrust-test-{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let _ = fs::remove_file(&path);
    path
}

#[test]
fn tree_edits_survive_save_and_reopen() {
    let path = tmp("tree.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_after(a, "b", Kind::Markdown);
    let c = d.add_child(a, "c", Kind::Json);
    d.set_body(c, "{\"zażółć\": 1}".into());
    d.save(0, false).unwrap();

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [a, c, b]);
    assert_eq!(d.get(c).unwrap().kind, Kind::Json);
    assert_eq!(d.body(c).unwrap(), "{\"zażółć\": 1}");
    assert!(d.move_right(b));
    assert!(d.move_up(b));
    assert!(!d.move_to(a, c, 0), "a node cannot move into itself");
    let props = Props {
        name: "B".into(),
        tags: "tag".into(),
        read_only: true,
        ..Default::default()
    };
    d.set_props(b, props.clone());
    d.save(0, false).unwrap();

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [a, b, c]);
    assert_eq!(d.get(b), Some(&props));
    assert_eq!(
        d.body(c).unwrap(),
        "{\"zażółć\": 1}",
        "moving siblings keeps the text"
    );
    assert!(d.move_left(b));
    assert_eq!(d.children(ROOT), [a, b]);
}

#[test]
fn trash_restores_and_empties() {
    let path = tmp("trash.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(a, "b", Kind::Text);
    let c = d.add_child(b, "c", Kind::Text);
    let z = d.add_child(ROOT, "z", Kind::Text);
    d.set_body(c, "keep me".into());
    d.delete(a);
    assert_eq!(d.walk(), [z]);
    assert!(!d.exists(c));
    d.save(0, false).unwrap();

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [z]);
    assert!(d.restore(a));
    assert_eq!(d.walk(), [a, b, c, z], "back in the old place");
    assert_eq!(d.body(c).unwrap(), "keep me");

    // A node whose parent is gone comes back at the top level.
    d.delete(c);
    d.delete(a);
    assert!(d.restore(c));
    assert_eq!(d.walk(), [z, c]);
    d.empty_trash();
    d.save(0, false).unwrap();
    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [z, c]);
    assert!(d.trash().is_empty());
    assert_eq!(d.body(c).unwrap(), "keep me");
}

#[test]
fn backup_holds_the_state_from_before_the_session() {
    let path = tmp("backup.crb");
    let backup = PathBuf::from(format!("{}~", path.display()));
    let _ = fs::remove_file(&backup);
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "old", Kind::Text);
    d.save(0, false).unwrap();

    let mut d = Doc::open(&path).unwrap();
    d.add_child(ROOT, "first", Kind::Text);
    d.save(3, false).unwrap();
    d.add_child(ROOT, "second", Kind::Text);
    d.save(3, false).unwrap();
    assert_eq!(Doc::open(&backup).unwrap().len(), 1);
}

#[test]
fn other_files_are_refused() {
    let text = tmp("not.crb");
    fs::write(
        &text,
        "just some text, long enough to not look like an empty database",
    )
    .unwrap();
    assert!(matches!(Doc::open(&text), Err(Error::NotADocument)));
    let sqlite = tmp("other.crb");
    rusqlite::Connection::open(&sqlite)
        .unwrap()
        .execute_batch("CREATE TABLE t (x)")
        .unwrap();
    assert!(matches!(Doc::open(&sqlite), Err(Error::NotADocument)));
}

#[test]
fn outside_changes_are_not_overwritten() {
    let path = tmp("outside.crb");
    let mut d = Doc::create(&path).unwrap();
    let mut other = Doc::open(&path).unwrap();
    other.add_child(ROOT, "theirs", Kind::Text);
    other.save(0, false).unwrap();
    d.add_child(ROOT, "mine", Kind::Text);
    assert!(matches!(d.save(0, false), Err(Error::ChangedOnDisk)));
    d.save(0, true).unwrap();
}

#[test]
fn save_as_onto_itself_through_a_link_keeps_the_file() {
    let path = tmp("self.crb");
    let link = tmp("self-link.crb");
    let mut d = Doc::create(&path).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.save_as(&link).unwrap();
    assert_eq!(Doc::open(Path::new(&path)).unwrap().walk(), [a]);
}

#[test]
fn export_writes_a_new_folder_with_unique_safe_names() {
    let path = tmp("exp.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "../a/b", Kind::Markdown);
    let child = d.add_child(a, "same", Kind::Text);
    d.add_child(a, "same", Kind::Text);
    d.add_child(a, "same.txt", Kind::Json);
    d.set_body(child, "hello".into());
    d.save(0, false).unwrap();
    let d = Doc::open(&path).unwrap();
    let out = tmp("out");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir(&out).unwrap();

    let (first, count) = export::tree(&d, ROOT, &out).unwrap();
    assert_eq!(count, 4);
    let sub = first.join("_a_b");
    assert!(first.join("_a_b.md").is_file());
    assert_eq!(fs::read_to_string(sub.join("same.txt")).unwrap(), "hello");
    assert!(sub.join("same (2).txt").is_file());
    assert!(sub.join("same.txt (2).json").is_file() || sub.join("same.txt.json").is_file());
    let (second, _) = export::tree(&d, ROOT, &out).unwrap();
    assert_ne!(first, second, "an earlier export is not overwritten");
}

#[test]
fn search_reports_character_offsets() {
    let path = tmp("search.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "Shopping list", Kind::Text);
    d.set_body(a, "żółw\nCat concat cat".into());
    let opts = search::Options {
        whole_word: true,
        ..Default::default()
    };
    let hits = search::all_nodes(&d, &search::build("cat", opts).unwrap(), 10).unwrap();
    let found: Vec<_> = hits.iter().map(|h| (h.line, h.start, h.end)).collect();
    assert_eq!(found, [(2, 5, 8), (2, 16, 19)]);
    assert_eq!(search::names(&d, "shl", 10), [a]);

    // Names and tags come first, then the texts.
    let b = d.add_child(ROOT, "other", Kind::Text);
    d.set_props(
        b,
        Props {
            name: "other".into(),
            tags: "list".into(),
            ..Default::default()
        },
    );
    d.set_body(b, "a list".into());
    let re = search::build("list", Default::default()).unwrap();
    let found: Vec<_> = search::all_nodes(&d, &re, 10)
        .unwrap()
        .iter()
        .map(|h| (h.node, h.line))
        .collect();
    assert_eq!(found, [(a, 0), (b, 0), (b, 1)]);
}

#[test]
fn moves_can_be_undone_in_order() {
    let mut d = Doc::create(&tmp("undo-move.crb")).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(ROOT, "b", Kind::Text);
    let c = d.add_child(ROOT, "c", Kind::Text);
    assert_eq!(d.undo_move(), None, "adding is not a move");
    assert!(d.move_to(c, ROOT, 0));
    assert!(d.move_to(a, b, 0));
    assert!(d.move_to(b, ROOT, 1), "already there");
    assert_eq!(d.walk(), [c, b, a]);
    assert_eq!(d.undo_move(), Some(a));
    assert_eq!(d.children(ROOT), [c, a, b]);
    assert_eq!(d.undo_move(), Some(c));
    assert_eq!(d.children(ROOT), [a, b, c]);
    assert_eq!(d.undo_move(), None);

    // A deleted node is skipped.
    d.move_up(b);
    d.move_up(c);
    d.delete(c);
    assert_eq!(d.undo_move(), Some(b));
    assert_eq!(d.children(ROOT), [a, b]);
}

#[test]
fn unsaved_changes_can_be_recovered() {
    let path = tmp("recover.crb");
    let recovery = tmp("recover.crb.recovery");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(ROOT, "b", Kind::Text);
    let gone = d.add_child(ROOT, "gone", Kind::Text);
    d.set_body(a, "saved a".into());
    d.set_body(b, "saved b".into());
    d.delete(gone);
    d.save(0, false).unwrap();

    // Edit, move, add, delete and purge, then stop without saving.
    let mut d = Doc::open(&path).unwrap();
    d.set_body(a, "unsaved a".into());
    d.empty_trash();
    let new = d.add_child(a, "new", Kind::Markdown);
    d.set_body(new, "new text".into());
    assert!(d.move_to(b, a, 0));
    d.write_recovery().unwrap();
    drop(d);

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [a, b], "the document itself is unchanged");
    let Found::Changes(changes) = d.find_recovery() else {
        panic!("no recovery")
    };
    d.apply_recovery(changes);
    assert!(d.is_dirty());
    assert_eq!(d.walk(), [a, b, new]);
    assert_eq!(d.children(a), [b, new]);
    assert!(d.trash().is_empty());
    assert_eq!(d.body(a).unwrap(), "unsaved a");
    assert_eq!(d.body(b).unwrap(), "saved b");
    d.save(0, false).unwrap();
    assert!(!recovery.exists(), "saving removes it");

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.walk(), [a, b, new]);
    assert_eq!(d.body(new).unwrap(), "new text");
}

#[test]
fn recovery_for_another_version_is_set_aside() {
    let path = tmp("stale.crb");
    let kept = tmp("stale.crb.recovery-old");
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "mine", Kind::Text);
    d.write_recovery().unwrap();

    let mut other = Doc::open(&path).unwrap();
    other.add_child(ROOT, "theirs", Kind::Text);
    other.save(0, false).unwrap();
    assert!(
        d.recovery_path().exists(),
        "another document's save leaves it"
    );

    let mut now = Doc::open(&path).unwrap();
    assert!(
        matches!(now.find_recovery(), Found::Nothing),
        "the other window still uses it"
    );
    drop(d);
    assert!(matches!(now.find_recovery(), Found::Unusable(p) if p == kept));
    assert!(matches!(now.find_recovery(), Found::Nothing));

    // A second one does not replace the first.
    let second = tmp("stale.crb.recovery-old-2");
    let mut d = Doc::open(&path).unwrap();
    let a = d.add_child(ROOT, "again", Kind::Markdown);
    d.set_body(a, "lost text".into());
    d.write_recovery().unwrap();
    drop(d);
    now.add_child(ROOT, "more", Kind::Text);
    now.save(0, false).unwrap();
    assert!(matches!(now.find_recovery(), Found::Unusable(p) if p == second));
    assert!(fs::read_to_string(&kept).unwrap().contains("mine"));

    // Its texts can be added as new notes.
    assert_eq!(now.import_recovery(&second).unwrap(), 1);
    let parent = *now.children(ROOT).last().unwrap();
    let note = now.children(parent)[0];
    assert_eq!(now.name(note), "again");
    assert_eq!(now.body(note).unwrap(), "lost text");
}

#[test]
fn each_window_has_its_own_recovery_file() {
    let path = tmp("windows.crb");
    let (first, second) = (tmp("windows.crb.recovery"), tmp("windows.crb.2.recovery"));
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "a", Kind::Text);
    d.save(0, false).unwrap();

    let mut one = Doc::open(&path).unwrap();
    let mut two = Doc::open(&path).unwrap();
    one.add_child(ROOT, "one", Kind::Text);
    two.add_child(ROOT, "two", Kind::Text);
    for _ in 0..2 {
        one.write_recovery().unwrap();
        two.write_recovery().unwrap();
    }
    assert!(fs::read_to_string(&first).unwrap().contains("one"));
    assert!(fs::read_to_string(&second).unwrap().contains("two"));
    assert!(matches!(d.find_recovery(), Found::Nothing));

    // One closes, the other crashes.
    one.remove_recovery();
    assert!(!first.exists() && second.exists());
    drop(two);
    let Found::Changes(changes) = d.find_recovery() else {
        panic!("no recovery")
    };
    assert!(
        matches!(one.find_recovery(), Found::Nothing),
        "offered in one window only"
    );
    changes.discard();
    assert!(!second.exists());
}

#[test]
fn notes_whose_parent_was_deleted_elsewhere_can_be_saved() {
    let path = tmp("orphan.crb");
    let mut d = Doc::create(&path).unwrap();
    let top = d.add_child(ROOT, "top", Kind::Text);
    let parent = d.add_child(top, "parent", Kind::Text);
    let child = d.add_child(parent, "child", Kind::Text);
    let renamed = d.add_child(parent, "old name", Kind::Text);
    d.set_body(parent, "parent text".into());
    d.set_body(renamed, "kept text".into());
    d.save(0, false).unwrap();

    for (n, save_as) in [false, true].into_iter().enumerate() {
        let path = {
            let copy = tmp(&format!("orphan-{n}.crb"));
            fs::copy(&path, &copy).unwrap();
            copy
        };
        let mut d = Doc::open(&path).unwrap();
        d.body(parent).unwrap();
        d.body(renamed).unwrap();
        let mut other = Doc::open(&path).unwrap();
        other.delete(top);
        other.empty_trash();
        other.save(0, false).unwrap();

        d.set_body(child, "mine".into());
        let mut props = d.get(renamed).unwrap().clone();
        props.name = "new name".into();
        d.set_props(renamed, props);
        let saved = if save_as {
            let target = tmp("orphan-copy.crb");
            d.save_as(&target).unwrap();
            target
        } else {
            d.save(0, true).unwrap();
            path
        };
        let mut d = Doc::open(&saved).unwrap();
        assert_eq!(d.walk(), [top, parent, child, renamed]);
        assert_eq!(d.body(child).unwrap(), "mine");
        assert_eq!(d.body(parent).unwrap(), "parent text");
        assert_eq!(d.body(renamed).unwrap(), "kept text");
        assert_eq!(d.name(renamed), "new name");
    }
}

#[test]
fn a_failed_save_as_changes_nothing() {
    let path = tmp("stay.crb");
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "a", Kind::Text);
    // A folder cannot be replaced by a file.
    let target = tmp("stay-folder.crb");
    let _ = fs::create_dir(&target);
    assert!(d.save_as(&target).is_err());
    assert_eq!(d.path(), path);
    assert!(d.is_dirty());
    let folder = path.parent().unwrap();
    let left = fs::read_dir(folder).unwrap().flatten().filter(|e| {
        let name = e.file_name();
        name.to_string_lossy().starts_with("stay-folder.crb.")
    });
    assert_eq!(left.count(), 0, "no temporary file stays");
    d.save(0, false).unwrap();
}

#[test]
fn copies_are_as_private_as_the_document() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let path = tmp("private.crb");
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "a", Kind::Text);
    d.save(0, false).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    let mut d = Doc::open(&path).unwrap();
    d.add_child(ROOT, "b", Kind::Text);
    d.save(1, false).unwrap();
    assert_eq!(mode(&PathBuf::from(format!("{}~", path.display()))), 0o600);
    let copy = tmp("private-copy.crb");
    d.save_as(&copy).unwrap();
    assert_eq!(mode(&copy), 0o600);
    // Also when the original is gone.
    fs::remove_file(&copy).unwrap();
    let rescued = tmp("private-rescued.crb");
    d.save_as(&rescued).unwrap();
    assert_eq!(mode(&rescued), 0o600);
}

#[test]
fn emptying_the_trash_erases_the_text_and_frees_the_space() {
    let path = tmp("erase.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.add_child(ROOT, "b", Kind::Text);
    d.set_body(a, "TOPSECRET ".repeat(50_000));
    d.save(0, false).unwrap();
    let before = fs::metadata(&path).unwrap().len();
    d.delete(a);
    d.empty_trash();
    d.save(0, false).unwrap();
    let file = fs::read(&path).unwrap();
    assert!((file.len() as u64) < before / 10);
    assert!(!file.windows(9).any(|w| w == b"TOPSECRET"));
    assert!(!d.changed_on_disk());
    assert_eq!(Doc::open(&path).unwrap().len(), 1);
}

#[test]
fn export_does_not_rely_on_upper_and_lower_case() {
    let path = tmp("case.crb");
    let mut d = Doc::create(&path).unwrap();
    let out = tmp("case-out");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir(&out).unwrap();
    d.add_child(ROOT, "Note", Kind::Text);
    d.add_child(ROOT, "note", Kind::Text);
    let (folder, _) = export::tree(&d, ROOT, &out).unwrap();
    assert!(folder.join("Note.txt").is_file());
    assert!(folder.join("note (2).txt").is_file());
}

#[test]
fn overwriting_keeps_notes_added_by_the_other_program() {
    let path = tmp("both.crb");
    let backup = PathBuf::from(format!("{}~", path.display()));
    let _ = fs::remove_file(&backup);
    let mut d = Doc::create(&path).unwrap();
    let old = d.add_child(ROOT, "old", Kind::Text);
    d.save(0, false).unwrap();
    // This session has already made its backup.
    d.set_body(old, "edited".into());
    d.save(1, false).unwrap();

    let mut other = Doc::open(&path).unwrap();
    let theirs = other.add_child(ROOT, "theirs", Kind::Text);
    other.set_body(theirs, "their text".into());
    other.save(0, false).unwrap();

    let mine = d.add_child(ROOT, "mine", Kind::Text);
    d.set_body(mine, "my text".into());
    assert_ne!(mine, theirs);
    d.save(1, true).unwrap();

    let mut d = Doc::open(&path).unwrap();
    assert_eq!(d.len(), 3);
    assert_eq!(d.body(theirs).unwrap(), "their text");
    assert_eq!(d.body(mine).unwrap(), "my text");
    let mut before = Doc::open(&backup).unwrap();
    assert_eq!(
        before.body(theirs).unwrap(),
        "their text",
        "the overwritten version is backed up"
    );
}

#[test]
fn damaged_parents_do_not_hang_or_hide_notes() {
    let path = tmp("damaged.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(a, "b", Kind::Text);
    let c = d.add_child(b, "c", Kind::Text);
    let own = d.add_child(ROOT, "own parent", Kind::Text);
    let orphan = d.add_child(ROOT, "orphan", Kind::Text);
    d.save(0, false).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    for (id, parent) in [(a, b), (own, own), (orphan, 12345)] {
        db.execute("UPDATE node SET parent_id=?2 WHERE id=?1", [id, parent])
            .unwrap();
    }
    drop(db);

    let d = Doc::open(&path).unwrap();
    let all = d.walk();
    assert_eq!(all.len(), 5, "every note is reachable");
    for id in [a, b, c, own, orphan] {
        assert!(d.exists(id));
        assert!(!d.breadcrumb(id).is_empty());
    }
    assert_eq!(d.parent(own), ROOT);
    assert_eq!(d.parent(orphan), ROOT);
}

#[test]
fn a_moved_file_can_still_be_saved_elsewhere() {
    let path = tmp("gone.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(a, "b", Kind::Markdown);
    let c = d.add_child(ROOT, "c", Kind::Text);
    d.set_body(a, "read".into());
    d.set_body(b, "never read".into());
    d.delete(c);
    d.save(0, false).unwrap();

    let mut d = Doc::open(&path).unwrap();
    assert!(d.path().is_absolute());
    assert_eq!(d.body(a).unwrap(), "read");
    fs::rename(&path, tmp("gone-elsewhere.crb")).unwrap();
    d.set_body(a, "edited".into());
    assert!(matches!(d.save(3, false), Err(Error::Missing)));
    assert!(
        matches!(d.save(3, true), Err(Error::Missing)),
        "forcing does not help"
    );

    let target = tmp("rescued.crb");
    assert_eq!(
        d.save_as(&target).unwrap(),
        2,
        "b and the trashed c were never read"
    );
    assert_eq!(d.path(), target);
    assert!(!d.is_dirty());

    let mut d = Doc::open(&target).unwrap();
    assert_eq!(d.walk(), [a, b]);
    assert_eq!(d.body(a).unwrap(), "edited");
    assert_eq!(d.body(b).unwrap(), "");
    assert_eq!(d.trash().len(), 1, "the trash is kept");
}

#[test]
fn a_deleted_file_can_be_saved_again_under_its_name() {
    let path = tmp("deleted.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.save(0, false).unwrap();
    fs::remove_file(&path).unwrap();
    d.set_body(a, "kept".into());
    assert_eq!(d.save_as(&path).unwrap(), 0);
    assert_eq!(Doc::open(&path).unwrap().body(a).unwrap(), "kept");
}

#[test]
fn read_only_files_are_reported_and_can_be_saved_elsewhere() {
    use std::os::unix::fs::PermissionsExt;
    let path = tmp("readonly.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.save(0, false).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        return; // Running as root: nothing is read only.
    }

    let mut d = Doc::open(&path).unwrap();
    assert!(d.is_read_only());
    d.set_body(a, "mine".into());
    assert!(matches!(d.save(0, false), Err(Error::ReadOnly)));

    let copy = tmp("readonly-copy.crb");
    d.save_as(&copy).unwrap();
    assert!(!d.is_read_only());
    assert_eq!(Doc::open(&copy).unwrap().body(a).unwrap(), "mine");
}

#[test]
fn a_note_deleted_by_another_program_is_reported_not_shown_empty() {
    let path = tmp("deleted-note.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    let b = d.add_child(ROOT, "b", Kind::Text);
    d.set_body(a, "kept".into());
    d.set_body(b, "theirs to delete".into());
    d.save(0, false).unwrap();

    let mut mine = Doc::open(&path).unwrap();
    let mut theirs = Doc::open(&path).unwrap();
    theirs.delete(b);
    theirs.empty_trash();
    theirs.save(0, false).unwrap();
    assert!(matches!(mine.body(b), Err(Error::NoSuchNote)));
    assert!(matches!(mine.read_body(b), Err(Error::NoSuchNote)));
    assert_eq!(mine.body(a).unwrap(), "kept");
}

#[test]
fn unloaded_texts_are_read_again_and_unsaved_ones_stay() {
    let path = tmp("unload.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.set_body(a, "saved".into());
    d.save(0, false).unwrap();
    d.set_body(a, "unsaved".into());
    d.unload(a);
    assert_eq!(
        d.body(a).unwrap(),
        "unsaved",
        "unsaved text is never dropped"
    );
    d.save(0, false).unwrap();
    d.unload(a);
    assert_eq!(d.read_body(a).unwrap(), "unsaved");
    assert_eq!(d.body(a).unwrap(), "unsaved");
}

#[test]
fn files_that_look_like_ours_are_left_alone() {
    let path = tmp("names.crb");
    let mine = tmp("names.crb.new");
    fs::write(&mine, "my own file").unwrap();
    let mut d = Doc::create(&path).unwrap();
    d.add_child(ROOT, "a", Kind::Text);
    d.save(3, false).unwrap();
    d.save_as(&path.with_file_name("names2.crb")).unwrap();
    d.save_as(&path).unwrap();
    assert_eq!(fs::read_to_string(&mine).unwrap(), "my own file");
}

#[test]
fn links_stay_links() {
    let (target, link) = (tmp("linked.crb"), tmp("the-link.crb"));
    // The file it leads to does not exist yet.
    std::os::unix::fs::symlink("linked.crb", &link).unwrap();
    Doc::create(&link).unwrap();
    assert!(target.is_file());
    let mut d = Doc::create(&tmp("source.crb")).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.save_as(&link).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(Doc::open(&target).unwrap().walk(), [a]);
}

#[test]
fn an_export_is_written_beside_the_old_file_first() {
    let path = tmp("export-keeps.crb");
    let mut d = Doc::create(&path).unwrap();
    let a = d.add_child(ROOT, "a", Kind::Text);
    d.set_body(a, "new".into());
    let target = tmp("export-keeps.txt");
    fs::write(&target, "old").unwrap();
    // A hard link: a file that is replaced leaves the other name as it was.
    let other = tmp("export-keeps-2.txt");
    fs::hard_link(&target, &other).unwrap();
    export::node(&d, a, &target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    assert_eq!(fs::read_to_string(&other).unwrap(), "old", "not in place");
}
