//! Unsaved changes, kept beside the document as `name.crb.recovery` so that
//! they survive a crash. Only what changed is written, as JSON.
//!
//! Each window with unsaved changes has its own file, the second one
//! `name.crb.2.recovery` and so on, and keeps it locked. A file that is not
//! locked was left behind by a window that is gone.

use super::{Doc, Kind, Node, Props, ROOT, with_suffix};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Windows that can have unsaved changes to one document at the same time.
const MAX_FILES: usize = 20;

#[derive(Serialize, Deserialize)]
struct Changes {
    /// The version of the document the changes belong to.
    base: Option<(SystemTime, u64)>,
    nodes: Vec<Entry>,
    purged: Vec<i64>,
}

/// The unsaved changes of an earlier run. Other windows cannot take them
/// while this exists.
pub struct Recovery {
    changes: Changes,
    path: PathBuf,
    lock: File,
}

impl Recovery {
    /// Deletes the changes for good.
    pub fn discard(self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: i64,
    parent: i64,
    position: usize,
    name: String,
    kind: String,
    tags: String,
    read_only: bool,
    created: i64,
    modified: i64,
    deleted: Option<i64>,
    /// None when the text did not change.
    body: Option<String>,
}

/// What `Doc::find_recovery` found.
pub enum Found {
    Nothing,
    Changes(Recovery),
    /// Changes that do not fit the document any more, moved to this file.
    Unusable(PathBuf),
}

/// The recovery files a document can have, in the order they are taken.
fn files(document: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    (1..=MAX_FILES).map(move |n| match n {
        1 => with_suffix(document, ".recovery"),
        n => with_suffix(document, &format!(".{n}.recovery")),
    })
}

/// Opens and locks a file no window is using. None if one is, or on failure.
fn take(path: &Path) -> Option<File> {
    let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
    // Where locks are not supported, assume it is left over.
    if matches!(file.try_lock(), Err(TryLockError::WouldBlock)) {
        return None;
    }
    // Its owner may have replaced it since we opened it.
    let same = fs::metadata(path).ok()?.ino() == file.metadata().ok()?.ino();
    same.then_some(file)
}

impl Doc {
    /// Our recovery file, or the one we would take first.
    pub fn recovery_path(&self) -> PathBuf {
        match &self.recovery {
            Some((path, _)) => path.clone(),
            None => with_suffix(&self.path, ".recovery"),
        }
    }

    /// Takes the first free recovery file.
    fn claim_recovery(&mut self) -> io::Result<PathBuf> {
        for path in files(&self.path) {
            // Readable by the owner only, whatever the document's permissions are.
            let new = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path);
            match new {
                Ok(file) => {
                    let _ = file.try_lock();
                    self.recovery = Some((path.clone(), file));
                    return Ok(path);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("too many recovery files"))
    }

    /// Saves the pending changes to the recovery file, or removes that file
    /// when there are none. The document itself is not touched.
    pub fn write_recovery(&mut self) -> io::Result<()> {
        if !self.is_dirty() {
            self.remove_recovery();
            return Ok(());
        }
        let nodes = self
            .nodes
            .iter()
            .filter(|(_, n)| n.dirty)
            .map(|(&id, n)| Entry {
                id,
                parent: n.parent,
                position: n.position,
                name: n.props.name.clone(),
                kind: n.props.kind.as_str().into(),
                tags: n.props.tags.clone(),
                read_only: n.props.read_only,
                created: n.created,
                modified: n.modified,
                deleted: n.deleted,
                body: n.body.clone().filter(|_| n.dirty_body),
            })
            .collect();
        let changes = Changes {
            base: self.stamp,
            nodes,
            purged: self.purged.clone(),
        };
        let path = match &self.recovery {
            Some((path, _)) => path.clone(),
            None => self.claim_recovery()?,
        };
        let tmp = with_suffix(&path, ".new");
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        // Locked before it gets its name, so it never looks left over.
        let _ = file.try_lock();
        file.write_all(&serde_json::to_vec(&changes)?)?;
        file.sync_all()?;
        fs::rename(&tmp, &path)?;
        self.recovery = Some((path, file));
        Ok(())
    }

    /// Removes our recovery file, if we have one.
    pub fn remove_recovery(&mut self) {
        if let Some((path, _lock)) = self.recovery.take() {
            let _ = fs::remove_file(path);
        }
    }

    /// Looks for changes left behind by an earlier run. There may be more:
    /// call it again once these are dealt with.
    pub fn find_recovery(&self) -> Found {
        for path in files(&self.path) {
            let Some(mut lock) = take(&path) else {
                continue;
            };
            let mut text = Vec::new();
            // An empty one is just being made by another window.
            if lock.read_to_end(&mut text).is_err() || text.is_empty() {
                continue;
            }
            match serde_json::from_slice::<Changes>(&text) {
                Ok(changes) if changes.base == self.stamp => {
                    return Found::Changes(Recovery {
                        changes,
                        path,
                        lock,
                    });
                }
                _ => {
                    let first = with_suffix(&self.path, ".recovery-old");
                    let kept = (2..)
                        .map(|n| with_suffix(&first, &format!("-{n}")))
                        .find(|p| !p.exists())
                        .filter(|_| first.exists())
                        .unwrap_or(first);
                    if fs::rename(&path, &kept).is_ok() {
                        return Found::Unusable(kept);
                    }
                }
            }
        }
        Found::Nothing
    }

    /// Adds the texts in a recovery file that no longer fits as new notes,
    /// below a new top level note. Returns how many there are.
    pub fn import_recovery(&mut self, file: &Path) -> io::Result<usize> {
        let changes: Changes = serde_json::from_slice(&fs::read(file)?)?;
        let texts: Vec<(Props, String)> = changes
            .nodes
            .into_iter()
            .filter(|e| e.deleted.is_none())
            .filter_map(|e| {
                let props = Props {
                    name: e.name,
                    kind: Kind::parse(&e.kind),
                    tags: e.tags,
                    read_only: e.read_only,
                };
                Some((props, e.body?))
            })
            .collect();
        if texts.is_empty() {
            return Ok(0);
        }
        let parent = self.add_child(ROOT, "Recovered notes", Kind::Text);
        let count = texts.len();
        for (props, text) in texts {
            self.insert(parent, usize::MAX, props, text);
        }
        Ok(count)
    }

    /// Applies recovered changes. They are unsaved, like any other edit.
    pub fn apply_recovery(&mut self, found: Recovery) {
        let Recovery {
            changes,
            path,
            lock,
        } = found;
        for e in changes.nodes {
            let old = self.nodes.remove(&e.id);
            let dirty_body = e.body.is_some();
            let node = Node {
                props: Props {
                    name: e.name,
                    kind: Kind::parse(&e.kind),
                    tags: e.tags,
                    read_only: e.read_only,
                },
                parent: e.parent,
                children: Vec::new(),
                position: e.position,
                created: e.created,
                modified: e.modified,
                deleted: e.deleted,
                body: e.body.or_else(|| old.and_then(|n| n.body)),
                dirty: true,
                dirty_body,
            };
            self.next_id = self.next_id.max(e.id + 1);
            self.nodes.insert(e.id, node);
        }
        for id in changes.purged {
            self.nodes.remove(&id);
            self.purged.push(id);
        }
        self.link();
        self.remove_recovery();
        self.recovery = Some((path, lock));
    }
}
