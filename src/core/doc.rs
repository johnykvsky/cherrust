//! A cherrust document: an SQLite file (`.crb`) with a tree of text notes.
//!
//! The tree is read on open, note texts on first use. Changes stay in memory
//! until `save`, which writes only what changed, in one transaction.
//! Deleted nodes go to a trash, kept in the file until it is emptied.

mod recovery;
pub use recovery::{Found, Recovery};

use super::atomic_file::{create_beside, resolve};
use rusqlite::{Connection, MAIN_DB, OpenFlags, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// "CRB1", stored in the file header to recognise our documents.
const APPLICATION_ID: i64 = 0x4352_4231;
const VERSION: i64 = 1;

/// Parent id of top level nodes. Stored as NULL.
pub const ROOT: i64 = 0;

const SCHEMA: &str = "
CREATE TABLE node (
  id        INTEGER PRIMARY KEY,
  parent_id INTEGER REFERENCES node(id) ON DELETE CASCADE,
  position  INTEGER NOT NULL,
  name      TEXT    NOT NULL,
  type      TEXT    NOT NULL CHECK (type IN ('text','markdown','json')),
  tags      TEXT    NOT NULL DEFAULT '',
  read_only INTEGER NOT NULL DEFAULT 0 CHECK (read_only IN (0,1)),
  created   INTEGER NOT NULL,
  modified  INTEGER NOT NULL,
  deleted   INTEGER
) STRICT;
CREATE TABLE body (
  node_id INTEGER PRIMARY KEY REFERENCES node(id) ON DELETE CASCADE,
  text    TEXT NOT NULL
) STRICT;
";

#[derive(Debug)]
pub enum Error {
    Db(rusqlite::Error),
    Io(std::io::Error),
    /// The file was changed by someone else since we read it.
    ChangedOnDisk,
    /// The file was moved or deleted since we read it.
    Missing,
    /// The file or its folder cannot be written.
    ReadOnly,
    /// The note is not in the document, or no longer in its file.
    NoSuchNote,
    NotADocument,
    NewerVersion,
    /// The document itself was chosen as the target of an export.
    OwnFile,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Db(e) => write!(f, "database error: {e}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::ChangedOnDisk => write!(f, "the file was changed by another program"),
            Error::Missing => write!(f, "the file was moved or deleted"),
            Error::ReadOnly => write!(f, "the file is read only"),
            Error::NoSuchNote => write!(
                f,
                "the note is not in the file; another program may have deleted it"
            ),
            Error::NotADocument => write!(f, "not a cherrust document"),
            Error::OwnFile => write!(f, "this file is the open document"),
            Error::NewerVersion => {
                write!(f, "the document was made by a newer version of cherrust")
            }
        }
    }
}

impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => Error::NotADocument,
            _ => Error::Db(e),
        }
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Text,
    Markdown,
    Json,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Text, Kind::Markdown, Kind::Json];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Markdown => "markdown",
            Kind::Json => "json",
        }
    }

    fn parse(s: &str) -> Kind {
        Kind::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .unwrap_or_default()
    }
}

/// The user editable properties of a node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Props {
    pub name: String,
    pub kind: Kind,
    pub tags: String,
    pub read_only: bool,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub props: Props,
    parent: i64,
    children: Vec<i64>,
    /// Index among siblings; for a trashed node, where it was.
    position: usize,
    created: i64,
    modified: i64,
    deleted: Option<i64>,
    body: Option<String>,
    dirty: bool,
    dirty_body: bool,
}

pub struct Doc {
    path: PathBuf,
    nodes: HashMap<i64, Node>,
    top: Vec<i64>,
    /// Roots of deleted subtrees, newest last.
    trash: Vec<i64>,
    purged: Vec<i64>,
    /// Where moved nodes were, as (node, parent, index), newest last. Kept
    /// only while the document is open.
    moves: Vec<(i64, i64, usize)>,
    /// Our recovery file. It stays locked while we use it, so that other
    /// windows leave it alone; the lock ends with the process, however it ends.
    recovery: Option<(PathBuf, fs::File)>,
    next_id: i64,
    stamp: Option<(SystemTime, u64)>,
    backed_up: bool,
    /// The file could not be opened for writing when last tried.
    read_only: bool,
    /// Permissions of the file, for copies made when it is gone.
    mode: Option<u32>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// An id for a new node: the time in microseconds, or `least` if that is
/// larger. Counting up from the highest id would let two programs editing the
/// same file give their new nodes the same one.
fn new_id(least: i64) -> i64 {
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64);
    micros.max(least)
}

/// Reads a text from the file. A note without a text row is empty; one
/// without a node row was deleted by another program.
fn read_body(db: &Connection, id: i64) -> Result<String> {
    let text: Option<Option<String>> = db
        .query_row(
            "SELECT body.text FROM node LEFT JOIN body ON body.node_id = node.id WHERE node.id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    text.map(Option::unwrap_or_default).ok_or(Error::NoSuchNote)
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Permissions of a file, always with write access for its owner.
fn mode(path: &Path) -> Option<u32> {
    let m = fs::metadata(path).ok()?;
    Some(m.permissions().mode() & 0o777 | 0o600)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

/// Lets `fill` write a new file, then puts it at `path`, replacing any file
/// there. On failure `path` is left as it was. With `mode`, nobody else can
/// read the file before it gets those permissions.
fn replace_file(
    path: &Path,
    mode: Option<u32>,
    fill: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let (tmp, _) = create_beside(path, if mode.is_some() { 0o600 } else { 0o666 })?;
    let write = || {
        fill(&tmp)?;
        if let Some(mode) = mode {
            // Some file systems have no permissions to set.
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode));
        }
        fs::rename(&tmp, path)?;
        Ok(())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Makes an empty file an empty document.
fn initialise(path: &Path) -> Result<()> {
    let db = Connection::open(path)?;
    db.execute_batch(SCHEMA)?;
    db.pragma_update(None, "application_id", APPLICATION_ID)?;
    db.pragma_update(None, "user_version", VERSION)?;
    Ok(())
}

/// Opens for writing when allowed, so that SQLite can roll back a journal
/// left by a crash.
fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .or_else(|_| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY))?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.pragma_update(None, "foreign_keys", true)?;
    // Overwrite deleted text; whether SQLite does so by default varies.
    db.pragma_update(None, "secure_delete", true)?;
    Ok(db)
}

impl Doc {
    /// Creates an empty document, replacing any file at `path`. If that is a
    /// link, it stays one.
    pub fn create(path: &Path) -> Result<Doc> {
        replace_file(&resolve(path), None, initialise)?;
        Doc::open(path)
    }

    pub fn open(path: &Path) -> Result<Doc> {
        let db = connect(path)?;
        let pragma = |name| db.pragma_query_value(None, name, |r| r.get::<_, i64>(0));
        if pragma("application_id")? != APPLICATION_ID {
            return Err(Error::NotADocument);
        }
        if pragma("user_version")? > VERSION {
            return Err(Error::NewerVersion);
        }
        let read_only = db.is_readonly(MAIN_DB)?;
        // Before reading the notes, so that no later change is missed, but
        // after the first query, which may have repaired the file.
        let stamp = stamp(path);

        let mut nodes = HashMap::new();
        let mut stmt = db.prepare(
            "SELECT id, parent_id, position, name, type, tags, read_only, created, modified, deleted
             FROM node",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let node = Node {
                props: Props {
                    name: r.get(3)?,
                    kind: Kind::parse(&r.get::<_, String>(4)?),
                    tags: r.get(5)?,
                    read_only: r.get(6)?,
                },
                parent: r.get::<_, Option<i64>>(1)?.unwrap_or(ROOT),
                children: Vec::new(),
                position: r.get::<_, i64>(2)?.max(0) as usize,
                created: r.get(7)?,
                modified: r.get(8)?,
                deleted: r.get(9)?,
                body: None,
                dirty: false,
                dirty_body: false,
            };
            nodes.insert(id, node);
        }
        drop(rows);
        drop(stmt);
        let next_id = nodes.keys().max().copied().unwrap_or(0) + 1;
        let mut doc = Doc {
            path: absolute(path),
            nodes,
            top: Vec::new(),
            trash: Vec::new(),
            purged: Vec::new(),
            moves: Vec::new(),
            recovery: None,
            next_id,
            stamp,
            backed_up: false,
            read_only,
            mode: mode(path),
        };
        doc.link();
        Ok(doc)
    }

    /// Moves nodes of a damaged file to the top level: those whose parent is
    /// missing, and one of each loop of parents, which would otherwise hang
    /// every walk up the tree.
    fn repair(&mut self) {
        let mut checked = HashSet::new();
        let mut ids: Vec<i64> = self.nodes.keys().copied().collect();
        ids.sort_unstable();
        for mut id in ids {
            let mut path = HashSet::new();
            while !checked.contains(&id) {
                path.insert(id);
                let parent = self.nodes[&id].parent;
                if parent == ROOT {
                    break;
                }
                if path.contains(&parent) || !self.nodes.contains_key(&parent) {
                    self.nodes.get_mut(&id).expect("walked node").parent = ROOT;
                    break;
                }
                id = parent;
            }
            checked.extend(path);
        }
    }

    /// Builds the child lists and the trash from each node's parent, position
    /// and deletion time.
    fn link(&mut self) {
        self.repair();
        let mut order: Vec<(usize, i64)> =
            self.nodes.iter().map(|(&id, n)| (n.position, id)).collect();
        order.sort_unstable();
        self.top.clear();
        for n in self.nodes.values_mut() {
            n.children.clear();
        }
        let mut deleted = Vec::new();
        for (_, id) in order {
            let n = &self.nodes[&id];
            match (n.deleted, n.parent) {
                (Some(when), _) => deleted.push((when, id)),
                (None, parent) => match self.nodes.get_mut(&parent) {
                    Some(p) => p.children.push(id),
                    None => self.top.push(id),
                },
            }
        }
        deleted.sort_unstable();
        self.trash = deleted.into_iter().map(|(_, id)| id).collect();
    }

    /// The absolute path of the file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// True if `path` is the file of this document, however it is spelled.
    pub fn is_own_file(&self, path: &Path) -> bool {
        let id = |p: &Path| fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        let own = id(&self.path);
        absolute(path) == self.path || (own.is_some() && id(path) == own)
    }

    /// True when the file could not be written when it was opened or last saved.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn is_dirty(&self) -> bool {
        !self.purged.is_empty() || self.nodes.values().any(|n| n.dirty || n.dirty_body)
    }

    /// Number of nodes outside the trash.
    pub fn len(&self) -> usize {
        self.walk().len()
    }

    pub fn is_empty(&self) -> bool {
        self.top.is_empty()
    }

    /// True for a node that is in the tree, not in the trash.
    pub fn exists(&self, mut id: i64) -> bool {
        while let Some(n) = self.nodes.get(&id) {
            if n.deleted.is_some() {
                return false;
            }
            if n.parent == ROOT {
                return true;
            }
            id = n.parent;
        }
        false
    }

    pub fn children(&self, parent: i64) -> &[i64] {
        if parent == ROOT {
            &self.top
        } else {
            self.nodes.get(&parent).map_or(&[], |n| &n.children)
        }
    }

    pub fn parent(&self, id: i64) -> i64 {
        self.nodes.get(&id).map_or(ROOT, |n| n.parent)
    }

    pub fn get(&self, id: i64) -> Option<&Props> {
        self.nodes.get(&id).map(|n| &n.props)
    }

    pub fn name(&self, id: i64) -> &str {
        self.get(id).map_or("", |p| &p.name)
    }

    /// All node ids in tree order.
    pub fn walk(&self) -> Vec<i64> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<i64> = self.top.iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            out.push(id);
            stack.extend(self.children(id).iter().rev());
        }
        out
    }

    /// Names from the top node down to `id`.
    pub fn breadcrumb(&self, mut id: i64) -> String {
        let mut names = Vec::new();
        while let Some(n) = self.nodes.get(&id) {
            names.push(n.props.name.as_str());
            id = n.parent;
        }
        names.reverse();
        names.join(" / ")
    }

    /// The text of a note, read from the file on first use and then kept.
    pub fn body(&mut self, id: i64) -> Result<&str> {
        let node = self.nodes.get_mut(&id).ok_or(Error::NoSuchNote)?;
        if node.body.is_none() {
            node.body = Some(read_body(&connect(&self.path)?, id)?);
        }
        Ok(node.body.as_deref().unwrap_or_default())
    }

    /// The text of a note, without keeping it in memory.
    pub fn read_body(&self, id: i64) -> Result<std::borrow::Cow<'_, str>> {
        match self
            .nodes
            .get(&id)
            .ok_or(Error::NoSuchNote)?
            .body
            .as_deref()
        {
            Some(body) => Ok(body.into()),
            None => Ok(read_body(&connect(&self.path)?, id)?.into()),
        }
    }

    /// Forgets the text of a note that has no unsaved changes, to free
    /// memory. It is read again when needed.
    pub fn unload(&mut self, id: i64) {
        if let Some(n) = self.nodes.get_mut(&id)
            && !n.dirty_body
        {
            n.body = None;
        }
    }

    /// Calls `f` with (node id, text) for every node of the tree, in order,
    /// without keeping the texts in memory. Stops when `f` returns false.
    pub fn for_each_body(&self, mut f: impl FnMut(i64, &str) -> bool) -> Result<()> {
        let db = connect(&self.path)?;
        let mut stmt = db.prepare("SELECT text FROM body WHERE node_id=?1")?;
        for id in self.walk() {
            let go_on = match self.nodes[&id].body.as_deref() {
                Some(body) => f(id, body),
                None => {
                    let mut rows = stmt.query([id])?;
                    match rows.next()? {
                        Some(r) => f(id, r.get_ref(0)?.as_str().unwrap_or("")),
                        None => true,
                    }
                }
            };
            if !go_on {
                break;
            }
        }
        Ok(())
    }

    pub fn set_body(&mut self, id: i64, text: String) {
        if let Some(n) = self.nodes.get_mut(&id)
            && n.body.as_deref() != Some(&text)
        {
            n.body = Some(text);
            n.dirty_body = true;
            n.dirty = true;
            n.modified = now();
        }
    }

    pub fn set_props(&mut self, id: i64, props: Props) {
        if let Some(n) = self.nodes.get_mut(&id)
            && n.props != props
        {
            n.props = props;
            n.dirty = true;
            n.modified = now();
        }
    }

    fn siblings(&mut self, parent: i64) -> &mut Vec<i64> {
        match self.nodes.get_mut(&parent) {
            Some(p) => &mut p.children,
            None => &mut self.top,
        }
    }

    /// Stores the order of a sibling list in the nodes that moved.
    fn renumber(&mut self, parent: i64) {
        for (i, id) in self.siblings(parent).clone().into_iter().enumerate() {
            let n = self.nodes.get_mut(&id).expect("listed node");
            if n.position != i || n.parent != parent {
                n.position = i;
                n.parent = parent;
                n.dirty = true;
            }
        }
    }

    fn index_of(&self, id: i64) -> usize {
        self.children(self.parent(id))
            .iter()
            .position(|&c| c == id)
            .unwrap_or(0)
    }

    fn insert(&mut self, parent: i64, index: usize, props: Props, body: String) -> i64 {
        let id = new_id(self.next_id);
        self.next_id = id + 1;
        let parent = if self.exists(parent) { parent } else { ROOT };
        let time = now();
        let node = Node {
            props,
            parent,
            children: Vec::new(),
            position: 0,
            created: time,
            modified: time,
            deleted: None,
            body: Some(body),
            dirty: true,
            dirty_body: true,
        };
        self.nodes.insert(id, node);
        let list = self.siblings(parent);
        list.insert(index.min(list.len()), id);
        self.renumber(parent);
        id
    }

    /// Adds a node as the last child of `parent`.
    pub fn add_child(&mut self, parent: i64, name: &str, kind: Kind) -> i64 {
        let props = Props {
            name: name.into(),
            kind,
            ..Default::default()
        };
        self.insert(parent, usize::MAX, props, String::new())
    }

    /// Adds a node right after `sibling`.
    pub fn add_after(&mut self, sibling: i64, name: &str, kind: Kind) -> i64 {
        if !self.exists(sibling) {
            return self.add_child(ROOT, name, kind);
        }
        let (parent, index) = (self.parent(sibling), self.index_of(sibling) + 1);
        let props = Props {
            name: name.into(),
            kind,
            ..Default::default()
        };
        self.insert(parent, index, props, String::new())
    }

    /// Copies one node, without its subnodes, right after the original.
    pub fn duplicate(&mut self, id: i64) -> Result<Option<i64>> {
        if !self.exists(id) {
            return Ok(None);
        }
        let body = self.body(id)?.to_string();
        let props = self.nodes[&id].props.clone();
        let (parent, index) = (self.parent(id), self.index_of(id) + 1);
        Ok(Some(self.insert(parent, index, props, body)))
    }

    /// True when `id` is `ancestor` or lies below it.
    pub fn is_inside(&self, mut id: i64, ancestor: i64) -> bool {
        while id != ROOT {
            if id == ancestor {
                return true;
            }
            id = self.parent(id);
        }
        false
    }

    /// Moves a node under `parent`, placed before the child now at `index`.
    pub fn move_to(&mut self, id: i64, parent: i64, index: usize) -> bool {
        if !self.exists(id)
            || (parent != ROOT && (!self.exists(parent) || self.is_inside(parent, id)))
        {
            return false;
        }
        let (old_parent, old_index) = (self.parent(id), self.index_of(id));
        let mut index = index;
        if old_parent == parent && old_index < index {
            index -= 1;
        }
        self.place(id, parent, index);
        if (self.parent(id), self.index_of(id)) != (old_parent, old_index) {
            self.moves.push((id, old_parent, old_index));
        }
        true
    }

    /// Takes a node out of the tree and puts it at `index` under `parent`.
    fn place(&mut self, id: i64, parent: i64, index: usize) {
        let (old_parent, old_index) = (self.parent(id), self.index_of(id));
        self.siblings(old_parent).remove(old_index);
        let list = self.siblings(parent);
        let index = index.min(list.len());
        list.insert(index, id);
        self.renumber(parent);
        if old_parent != parent {
            self.renumber(old_parent);
        }
    }

    /// Puts the most recently moved node back and returns it. Moves of nodes
    /// that have since been deleted are skipped.
    pub fn undo_move(&mut self) -> Option<i64> {
        while let Some((id, parent, index)) = self.moves.pop() {
            let possible = parent == ROOT || (self.exists(parent) && !self.is_inside(parent, id));
            if self.exists(id) && possible {
                self.place(id, parent, index);
                return Some(id);
            }
        }
        None
    }

    pub fn move_up(&mut self, id: i64) -> bool {
        let i = self.index_of(id);
        i > 0 && self.move_to(id, self.parent(id), i - 1)
    }

    pub fn move_down(&mut self, id: i64) -> bool {
        let (parent, i) = (self.parent(id), self.index_of(id));
        i + 1 < self.children(parent).len() && self.move_to(id, parent, i + 2)
    }

    /// Makes the node a sibling following its parent.
    pub fn move_left(&mut self, id: i64) -> bool {
        let parent = self.parent(id);
        parent != ROOT && {
            let index = self.index_of(parent) + 1;
            self.move_to(id, self.parent(parent), index)
        }
    }

    /// Makes the node the last child of the sibling above it.
    pub fn move_right(&mut self, id: i64) -> bool {
        let (parent, i) = (self.parent(id), self.index_of(id));
        i > 0 && {
            let new_parent = self.children(parent)[i - 1];
            self.move_to(id, new_parent, usize::MAX)
        }
    }

    /// Moves a node with all its subnodes to the trash.
    pub fn delete(&mut self, id: i64) {
        if !self.exists(id) {
            return;
        }
        let (parent, index) = (self.parent(id), self.index_of(id));
        self.siblings(parent).remove(index);
        self.renumber(parent);
        let n = self.nodes.get_mut(&id).expect("existing node");
        n.deleted = Some(now());
        n.position = index;
        n.dirty = true;
        self.trash.push(id);
    }

    /// Deleted subtrees as (node id, time of deletion), newest first.
    pub fn trash(&self) -> Vec<(i64, i64)> {
        self.trash
            .iter()
            .rev()
            .map(|&id| (id, self.nodes[&id].deleted.unwrap_or(0)))
            .collect()
    }

    /// Puts a trashed node back where it was, or at the top level if its
    /// parent is gone.
    pub fn restore(&mut self, id: i64) -> bool {
        let Some(i) = self.trash.iter().position(|&t| t == id) else {
            return false;
        };
        self.trash.remove(i);
        let n = &self.nodes[&id];
        let (parent, index) = if n.parent == ROOT || self.exists(n.parent) {
            (n.parent, n.position)
        } else {
            (ROOT, usize::MAX)
        };
        let list = self.siblings(parent);
        let index = index.min(list.len());
        list.insert(index, id);
        let n = self.nodes.get_mut(&id).expect("trashed node");
        n.deleted = None;
        n.dirty = true;
        self.renumber(parent);
        true
    }

    /// Removes everything in the trash for good.
    pub fn empty_trash(&mut self) {
        let doomed: Vec<i64> = self
            .nodes
            .keys()
            .copied()
            .filter(|&id| !self.exists(id))
            .collect();
        for id in doomed {
            self.nodes.remove(&id);
            self.purged.push(id);
        }
        self.trash.clear();
    }

    pub fn changed_on_disk(&self) -> bool {
        stamp(&self.path) != self.stamp
    }

    /// The version of the file we last read or wrote.
    pub fn known_stamp(&self) -> Option<(SystemTime, u64)> {
        self.stamp
    }

    /// Identifies the file's current version. None when it is missing.
    pub fn disk_stamp(&self) -> Option<(SystemTime, u64)> {
        stamp(&self.path)
    }

    /// Writes pending changes. Before the first write after opening, up to
    /// `backups` older versions are kept as `name~`, `name~~` and so on.
    /// `force` overwrites changes made by others, after backing up their version.
    /// A missing file is not recreated: use `save_as` for that.
    pub fn save(&mut self, backups: u32, force: bool) -> Result<()> {
        if self.disk_stamp().is_none() {
            return Err(Error::Missing);
        }
        if !self.is_dirty() {
            self.remove_recovery();
            return Ok(());
        }
        let outside = self.changed_on_disk();
        if outside && !force {
            return Err(Error::ChangedOnDisk);
        }
        let mut db = connect(&self.path)?;
        self.read_only = db.is_readonly(MAIN_DB)?;
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        if outside || !self.backed_up {
            rotate_backups(&db, &self.path, backups)?;
            self.backed_up = true;
        }
        self.write_changes(&mut db, false)?;
        drop(db);
        self.mark_saved();
        Ok(())
    }

    /// Writes changed nodes, or `all` of them, and deletes purged ones. Nodes
    /// that another program deleted come back if we changed them or something
    /// below them: without its parent a note could not be written at all.
    fn write_changes(&self, db: &mut Connection, all: bool) -> Result<()> {
        let tx = db.transaction()?;
        // A new node may be written before its new parent.
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        {
            let mut exists = tx.prepare("SELECT 1 FROM node WHERE id=?1")?;
            // Ids to write, and whether the file lacks them.
            let mut ids: HashMap<i64, bool> = HashMap::new();
            for (&id, _) in self.nodes.iter().filter(|(_, n)| all || n.dirty) {
                ids.insert(id, !exists.exists([id])?);
            }
            for id in ids.keys().copied().collect::<Vec<_>>() {
                let mut up = self.nodes[&id].parent;
                while up != ROOT && !ids.contains_key(&up) && !exists.exists([up])? {
                    ids.insert(up, true);
                    up = self.parent(up);
                }
            }
            // An upsert, because REPLACE would cascade and delete the text.
            let mut node = tx.prepare(
                "INSERT INTO node (id, parent_id, position, name, type, tags, read_only, created, modified, deleted)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(id) DO UPDATE SET parent_id=?2, position=?3, name=?4, type=?5, tags=?6,
                   read_only=?7, created=?8, modified=?9, deleted=?10",
            )?;
            let mut body = tx.prepare(
                "INSERT INTO body (node_id, text) VALUES (?1,?2) ON CONFLICT(node_id) DO UPDATE SET text=?2",
            )?;
            for (id, missing) in ids {
                let n = &self.nodes[&id];
                node.execute(params![
                    id,
                    Some(n.parent).filter(|&p| p != ROOT),
                    n.position as i64,
                    n.props.name,
                    n.props.kind.as_str(),
                    n.props.tags,
                    n.props.read_only,
                    n.created,
                    n.modified,
                    n.deleted,
                ])?;
                // A note without a text row is empty.
                if let Some(text) = n.body.as_deref().filter(|_| missing || n.dirty_body) {
                    body.execute(params![id, text])?;
                }
            }
            let mut delete = tx.prepare("DELETE FROM node WHERE id=?1")?;
            for id in &self.purged {
                delete.execute([id])?;
            }
        }
        tx.commit()?;
        if !self.purged.is_empty() {
            // Give the space back. The changes are safe even if this fails.
            let _ = db.execute_batch("VACUUM");
        }
        Ok(())
    }

    /// Everything is in the file now.
    fn mark_saved(&mut self) {
        for n in self.nodes.values_mut() {
            n.dirty = false;
            n.dirty_body = false;
        }
        self.purged.clear();
        self.stamp = stamp(&self.path);
        self.mode = mode(&self.path);
        self.remove_recovery();
    }

    /// Writes the document, with pending changes, to a new file and switches to it.
    /// A link at `path` stays one, and the file it leads to is replaced.
    /// If that fails, the document and any file at `path` stay as they were.
    /// This also works when the current file is gone: the new one is then
    /// written from memory. Returns the number of notes whose text was never
    /// read from the lost file, and which are therefore saved empty.
    pub fn save_as(&mut self, path: &Path) -> Result<usize> {
        let path = absolute(path);
        let source = self.disk_stamp().is_some();
        // Copying a file onto itself would empty it, however the path is spelled.
        let same = source
            && (path == self.path
                || matches!((fs::canonicalize(&path), fs::canonicalize(&self.path)), (Ok(a), Ok(b)) if a == b));
        if same {
            self.save(0, false)?;
            return Ok(0);
        }
        replace_file(&resolve(&path), mode(&self.path).or(self.mode), |tmp| {
            if source {
                copy_into(&connect(&self.path)?, tmp)?;
            } else {
                initialise(tmp)?;
            }
            self.write_changes(&mut connect(tmp)?, !source)
        })?;
        let lost = if source {
            0
        } else {
            self.nodes.values().filter(|n| n.body.is_none()).count()
        };
        self.path = path;
        self.backed_up = true;
        self.read_only = false;
        self.mark_saved();
        Ok(lost)
    }
}

/// Copies the database into the empty file `target`. SQLite makes the copy, so
/// it is consistent even if another program writes meanwhile; a plain file
/// copy could catch half of a write.
fn copy_into(db: &Connection, target: &Path) -> Result<()> {
    Ok(db.backup(MAIN_DB, target, rusqlite::backup::NO_PROGRESS)?)
}

/// Keeps up to `count` older versions as `name~`, `name~~` and so on, with the
/// permissions of the document.
fn rotate_backups(db: &Connection, path: &Path, count: u32) -> Result<()> {
    if count == 0 {
        return Ok(());
    }
    let name = |n: u32| with_suffix(path, &"~".repeat(n as usize));
    for n in (1..count).rev() {
        if name(n).exists() {
            fs::rename(name(n), name(n + 1))?;
        }
    }
    replace_file(&name(1), mode(path), |tmp| copy_into(db, tmp))
}
