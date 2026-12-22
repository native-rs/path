//! The look kept for all applications in `%LOCALAPPDATA%\native\core\look.v1.txt`: lines
//! `key=value` as [`crate::Profile`] stores them, with the accent of each application in
//! `accent.<app>=`. It has no single writer: an application changes its own accent, Hub
//! changes any. Core settings stay in their own file, which only Hub writes.
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const LIMIT: u64 = 32 * 1024;

fn file(root: &Path) -> PathBuf {
    root.join("native").join("core").join("look.v1.txt")
}

fn root() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Only absence means nothing chosen yet; a file that cannot be read is an error, so that
/// an edit never replaces choices it has not seen.
fn read(root: &Path) -> io::Result<String> {
    let file = match File::open(file(root)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    let mut text = String::new();
    if file.take(LIMIT + 1).read_to_string(&mut text)? as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(text)
}

/// The look under `root` (the local application data folder). Absent or unreadable reads as
/// empty: every application then shows its own accent.
pub fn look_in(root: &Path) -> String {
    read(root).unwrap_or_default()
}

/// Reads the current text, applies the change and publishes by same-directory rename, so a
/// reader sees either the old look or the new one. Two writers at the same instant keep the
/// later change only.
pub fn edit_look_in(root: &Path, change: impl FnOnce(&str) -> String) -> io::Result<()> {
    let next = change(&read(root)?);
    if next.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let path = file(root);
    let parent = path.parent().expect("the look is in a folder");
    fs::create_dir_all(parent)?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp = parent.join(format!(
        ".look-{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::write(&tmp, next).and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// The look of this person.
pub fn look() -> String {
    root().map(|root| look_in(&root)).unwrap_or_default()
}

/// Changes the look of this person; see [`edit_look_in`].
pub fn edit_look(change: impl FnOnce(&str) -> String) -> io::Result<()> {
    edit_look_in(&root()?, change)
}
