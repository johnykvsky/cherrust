//! Unsaved changes, kept beside the document as `name.crb.recovery` so that
//! they survive a crash. Only what changed is written, as JSON.

use super::{Doc, Kind, Node, Props};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::SystemTime;
use std::{fs, io, process};

/// The unsaved changes of one document.
#[derive(Clone, Serialize, Deserialize)]
pub struct Recovery {
    /// The process that wrote this.
    pid: u32,
    /// The version of the document the changes belong to.
    base: Option<(SystemTime, u64)>,
    nodes: Vec<Entry>,
    purged: Vec<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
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

/// True when another running cherrust has this process id.
fn running_elsewhere(pid: u32) -> bool {
    let name = |p: String| fs::read_to_string(format!("/proc/{p}/comm")).ok();
    pid != process::id() && name(pid.to_string()).is_some_and(|n| Some(n) == name("self".into()))
}

impl Doc {
    pub fn recovery_path(&self) -> PathBuf {
        let mut path = self.path.as_os_str().to_owned();
        path.push(".recovery");
        path.into()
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
        let changes = Recovery {
            pid: process::id(),
            base: self.stamp,
            nodes,
            purged: self.purged.clone(),
        };
        let path = self.recovery_path();
        let mut tmp = path.clone().into_os_string();
        tmp.push(".new");
        // Readable by the owner only, whatever the document's permissions are.
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(&serde_json::to_vec(&changes)?)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        self.has_recovery = true;
        Ok(())
    }

    /// Removes the recovery file, if this document wrote or restored it.
    pub fn remove_recovery(&mut self) {
        if self.has_recovery {
            self.delete_recovery();
        }
    }

    /// Removes the recovery file, whoever wrote it.
    pub fn delete_recovery(&mut self) {
        let _ = fs::remove_file(self.recovery_path());
        self.has_recovery = false;
    }

    /// Looks for changes left behind by an earlier run.
    pub fn find_recovery(&self) -> Found {
        let path = self.recovery_path();
        let Ok(text) = fs::read(&path) else {
            return Found::Nothing;
        };
        match serde_json::from_slice::<Recovery>(&text) {
            // Another window has the document open: the file is in use.
            Ok(r) if running_elsewhere(r.pid) => Found::Nothing,
            Ok(r) if r.base == self.stamp => Found::Changes(r),
            _ => {
                let mut kept = path.clone().into_os_string();
                kept.push("-old");
                match fs::rename(&path, &kept) {
                    Ok(()) => Found::Unusable(kept.into()),
                    Err(_) => Found::Nothing,
                }
            }
        }
    }

    /// Applies recovered changes. They are unsaved, like any other edit.
    pub fn apply_recovery(&mut self, changes: Recovery) {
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
        self.has_recovery = true;
    }
}
