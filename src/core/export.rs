//! Writing notes out as ordinary files.

use super::atomic_file;
use super::doc::{Doc, Error, Kind, ROOT, Result};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn extension(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "txt",
        Kind::Markdown => "md",
        Kind::Json => "json",
    }
}

/// A node name made safe to use as a file name.
pub fn file_stem(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c == '/' || c.is_control() { '_' } else { c })
        .collect();
    // Leave room for a number and an extension within the 255 byte limit.
    while out.len() > 200 {
        out.pop();
    }
    let out = out.trim().trim_start_matches('.').trim();
    if out.is_empty() {
        "untitled".into()
    } else {
        out.into()
    }
}

/// Writes one node to `path`, replacing it, unless it is the document itself.
pub fn node(doc: &Doc, id: i64, path: &Path) -> Result<()> {
    if doc.is_own_file(path) {
        return Err(Error::OwnFile);
    }
    atomic_file::write(path, doc.read_body(id)?.as_bytes())?;
    Ok(())
}

/// Exports `root` and its subnodes (ROOT for the whole document) into a new
/// folder inside `parent`, so nothing existing is overwritten. A node becomes
/// a file; its subnodes go into a folder of the same name. Returns the new
/// folder and the number of files.
pub fn tree(doc: &Doc, root: i64, parent: &Path) -> Result<(PathBuf, usize)> {
    let name = if root == ROOT {
        doc.path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        file_stem(doc.name(root))
    };
    let mut target = parent.join(format!("{name}-export"));
    let mut n = 2;
    while target.exists() {
        target = parent.join(format!("{name}-export-{n}"));
        n += 1;
    }
    fs::create_dir(&target)?;
    let top = if root == ROOT {
        doc.children(ROOT).to_vec()
    } else {
        vec![root]
    };
    let mut count = 0;
    let mut queue = vec![(top, target.clone())];
    while let Some((ids, dir)) = queue.pop() {
        let mut used = HashSet::new();
        for id in ids {
            let stem = file_stem(doc.name(id));
            let ext = extension(doc.get(id).map(|p| p.kind).unwrap_or_default());
            let children = doc.children(id).to_vec();
            // Both the file and the folder name must be free, also on disks that
            // take "Note" and "note" for the same name.
            let (mut unique, mut n) = (stem.clone(), 2);
            while used.contains(&unique.to_lowercase())
                || used.contains(&format!("{unique}.{ext}").to_lowercase())
            {
                unique = format!("{stem} ({n})");
                n += 1;
            }
            let file = format!("{unique}.{ext}");
            fs::File::create_new(dir.join(&file))?.write_all(doc.read_body(id)?.as_bytes())?;
            used.insert(file.to_lowercase());
            used.insert(unique.to_lowercase());
            count += 1;
            if !children.is_empty() {
                let sub = dir.join(&unique);
                fs::create_dir(&sub)?;
                queue.push((children, sub));
            }
        }
    }
    Ok((target, count))
}
