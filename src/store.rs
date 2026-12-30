//! The program's own folders, used only to clean up after an interruption.
//!
//! * `state`: while a job runs, the location of its temporary file.
//! * `views`: the readable copies made by Peek, while they are open.
//!
//! Deliberately no log and no history: a list of what was encrypted, and when,
//! would tell a snoop exactly where to look.
//!
//! Each running copy of the program holds a lock on its own files. Whatever is no
//! longer locked was left behind by a crash or power cut.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const TEMP_PREFIX: &str = ".rasher-";
const VIEW_PREFIX: &str = "view-";
const LOCK: &str = "lock";

static SESSION: Mutex<Option<File>> = Mutex::new(None);

#[cfg(not(test))]
fn folder(kind: &str) -> Option<PathBuf> {
    // Readable copies go in the cache folder, which backups usually skip.
    let base = if kind == "views" { dirs::cache_dir() } else { dirs::data_local_dir() };
    Some(base?.join("rasher-crypt").join(kind))
}

#[cfg(test)]
fn folder(kind: &str) -> Option<PathBuf> {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    Some(ROOT.get_or_init(|| tempfile::tempdir().unwrap()).path().join(kind))
}

/// Create a folder only this user can look into.
fn private_folder(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700).create(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    builder.create(path)
}

/// Remember a temporary file or folder until the current job ends. Best effort:
/// not being able to must not stop the job.
pub fn note(path: &Path) {
    let Some(text) = path.to_str().filter(|t| !t.contains('\n')) else { return };
    let mut session = SESSION.lock().unwrap();
    if session.is_none() {
        *session = folder("state").and_then(|dir| new_session(&dir).ok());
    }
    if let Some(file) = session.as_mut() {
        let _ = writeln!(file, "{text}").and_then(|_| file.sync_data());
    }
}

fn new_session(dir: &Path) -> io::Result<File> {
    private_folder(dir)?;
    let (file, _) = tempfile::Builder::new()
        .prefix("session-")
        .suffix(".txt")
        .append(true)
        .tempfile_in(dir)?
        .keep()?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

/// The job is over and has cleaned up after itself.
pub fn job_done() {
    if let Some(file) = SESSION.lock().unwrap().as_ref() {
        let _ = file.set_len(0);
    }
}

/// A new private folder for one readable copy, and the lock that marks it as in use.
pub fn new_view() -> io::Result<(PathBuf, File)> {
    let root = folder("views").ok_or_else(|| io::Error::other("No folder for temporary copies"))?;
    private_folder(&root)?;
    let dir = tempfile::Builder::new().prefix(VIEW_PREFIX).tempdir_in(root)?;
    let lock = File::create(dir.path().join(LOCK))?;
    lock.try_lock().map_err(io::Error::from)?;
    fs::create_dir(dir.path().join("files"))?;
    Ok((dir.keep(), lock))
}

/// Things an earlier, interrupted run left behind. They may be readable.
pub fn leftovers() -> Vec<PathBuf> {
    match (folder("state"), folder("views")) {
        (Some(state), Some(views)) => leftovers_in(&state, &views),
        _ => vec![],
    }
}

fn leftovers_in(state: &Path, views: &Path) -> Vec<PathBuf> {
    let list = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut found = Vec::new();
    for path in list(state) {
        let Some(mut file) = abandoned(&path) else { continue };
        let mut text = String::new();
        let _ = file.read_to_string(&mut text);
        // Never trust the file enough to offer deleting anything but our own temp files.
        let ours = |p: &PathBuf| {
            p.is_absolute()
                && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TEMP_PREFIX))
                && fs::symlink_metadata(p).is_ok()
        };
        let before = found.len();
        found.extend(text.lines().map(PathBuf::from).filter(ours));
        drop(file);
        if found.len() == before {
            let _ = fs::remove_file(path);
        }
    }
    for dir in list(views) {
        let is_view = dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with(VIEW_PREFIX));
        let lock = dir.join(LOCK);
        if is_view && (abandoned(&lock).is_some() || !lock.exists()) {
            found.push(dir);
        }
    }
    found
}

/// Opens the file only if no running copy of the program holds its lock.
fn abandoned(path: &Path) -> Option<File> {
    let file = File::options().read(true).write(true).open(path).ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(TryLockError::WouldBlock | TryLockError::Error(_)) => None,
    }
}

/// Delete a file, link or folder, including read-only contents. Links are not followed.
pub fn remove(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return fs::remove_file(path);
    }
    fs::remove_dir_all(path).or_else(|_| {
        unlock_tree(path);
        fs::remove_dir_all(path)
    })
}

fn unlock_tree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if meta.is_symlink() {
        return;
    }
    let mut mode = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        mode.set_mode(mode.mode() | if meta.is_dir() { 0o700 } else { 0 });
    }
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    mode.set_readonly(false);
    let _ = fs::set_permissions(path, mode);
    if meta.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            unlock_tree(&entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_abandoned_things_that_are_ours() {
        let t = tempfile::tempdir().unwrap();
        let (state, views) = (t.path().join("state"), t.path().join("views"));
        let ours = t.path().join(".rasher-abc");
        let precious = t.path().join("precious.txt");
        fs::write(&ours, "x").unwrap();
        fs::write(&precious, "x").unwrap();
        fs::create_dir_all(views.join("view-1/files")).unwrap();
        File::create(views.join("view-1/lock")).unwrap();

        let mut session = new_session(&state).unwrap();
        for p in [&ours, &precious, &t.path().join(".rasher-gone")] {
            writeln!(session, "{}", p.display()).unwrap();
        }
        let view_lock = File::open(views.join("view-1/lock")).unwrap();
        view_lock.try_lock().unwrap();
        assert!(leftovers_in(&state, &views).is_empty(), "still in use");

        drop((session, view_lock));
        assert_eq!(leftovers_in(&state, &views), [ours.clone(), views.join("view-1")]);
        for p in leftovers_in(&state, &views) {
            remove(&p).unwrap();
        }
        assert!(leftovers_in(&state, &views).is_empty());
        assert!(precious.exists());
        assert_eq!(fs::read_dir(&state).unwrap().count(), 0, "the record is gone too");
    }

    #[cfg(unix)]
    #[test]
    fn removes_read_only_folders_but_not_link_targets() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let (dir, outside) = (t.path().join("d"), t.path().join("outside"));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), "x").unwrap();
        fs::write(dir.join("sub/f"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        fs::set_permissions(dir.join("sub"), fs::Permissions::from_mode(0o500)).unwrap();
        remove(&dir).unwrap();
        assert!(!dir.exists() && outside.join("keep").exists());
    }
}
