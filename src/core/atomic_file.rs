//! Saving that never leaves half a file behind.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Where a path leads, also when it is a link to a file that does not exist.
pub fn resolve(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    // As many links as Linux follows.
    for _ in 0..40 {
        match fs::read_link(&path) {
            Ok(target) => path = path.parent().unwrap_or(Path::new("")).join(target),
            Err(_) => break,
        }
    }
    path
}

/// Makes an empty file beside `path`, under a name that nothing uses yet.
pub fn create_beside(path: &Path, mode: u32) -> io::Result<(PathBuf, File)> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file path"))?;
    for n in 0..1000 {
        let mut new = name.to_os_string();
        new.push(format!(".{}-{n}.tmp", std::process::id()));
        let new = path.with_file_name(new);
        let made = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&new);
        match made {
            Ok(file) => return Ok((new, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name for a temporary file"))
}

/// Replaces `path` completely or not at all. Links stay links, and the file
/// keeps its permissions.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let target = resolve(path);
    let old = fs::metadata(&target).ok().map(|m| m.permissions());
    if old.as_ref().is_some_and(fs::Permissions::readonly) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    let (temp, mut file) = create_beside(&target, 0o666)?;
    let result = (|| {
        file.write_all(data)?;
        if let Some(old) = old {
            file.set_permissions(old)?;
        }
        file.sync_all()?;
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    // The swap itself should survive a power cut too. Not every disk can.
    if let Some(folder) = target.parent().filter(|f| !f.as_os_str().is_empty()) {
        let _ = File::open(folder).and_then(|f| f.sync_all());
    }
    Ok(())
}
