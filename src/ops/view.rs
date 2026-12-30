//! Peek: open a readable copy for a while, then lock it away again.

use super::pieces::{Hash, Source, hash_reader};
use super::*;
use crate::store;

pub struct View {
    dir: PathBuf,
    /// Held while the copy exists, so another run does not take it for a leftover.
    lock: Option<File>,
    /// What to show the user.
    pub top: PathBuf,
    src: PathBuf,
    password: SecretString,
    /// Changes can be put back into a single encrypted file, not into pieces.
    pub can_save: bool,
    before: Vec<(PathBuf, Option<Hash>)>,
}

/// Clutter that viewers and file managers leave without the user changing anything.
fn is_clutter(path: &Path) -> bool {
    let name = lower_name(path);
    [".ds_store", "thumbs.db", "desktop.ini", ".directory"].contains(&name.as_str())
        || name.starts_with("~$")
        || name.starts_with(".~lock.")
        || name.ends_with(".swp")
}

impl View {
    pub fn open(src: &Path, password: &SecretString, progress: &Progress) -> Result<Self> {
        let can_save = !Source::open(src)?.is_pieces;
        let (dir, lock) = store::new_view()?;
        // From here on, dropping the view cleans up.
        let mut view = Self {
            top: dir.join("files"),
            dir,
            lock: Some(lock),
            src: src.into(),
            password: password.clone(),
            can_save,
            before: vec![],
        };
        view.top = decrypt_to(src, password, false, &view.files(), progress)?.path;
        view.before = view.fingerprint(progress)?;
        Ok(view)
    }

    fn files(&self) -> PathBuf {
        self.dir.join("files")
    }

    pub fn name(&self) -> String {
        self.top.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn fingerprint(&self, progress: &Progress) -> Result<Vec<(PathBuf, Option<Hash>)>> {
        let items = scan(&self.files(), progress)?;
        progress.start("Looking for changes".into(), total_size(&items));
        let mut out = Vec::new();
        for item in items.into_iter().filter(|i| !is_clutter(&i.rel)) {
            let hash = match item.kind {
                Kind::Dir => None,
                Kind::File(_) => Some(hash_reader(File::open(&item.abs)?, progress)?.0),
                Kind::Link(to) => Some(hash_reader(to.as_os_str().as_encoded_bytes(), progress)?.0),
            };
            out.push((item.rel, hash));
        }
        out.sort();
        Ok(out)
    }

    pub fn changed(&self, progress: &Progress) -> Result<bool> {
        Ok(self.fingerprint(progress)? != self.before)
    }

    /// Encrypt the changed copy, check it, and only then replace the encrypted file.
    pub fn save(&mut self, progress: &Progress) -> Result<()> {
        if !self.can_save {
            bail!("Changes cannot be saved back into pieces. Copy the changed file somewhere first.");
        }
        let extra = fs::read_dir(self.files())?
            .flatten()
            .any(|e| e.path() != self.top && !is_clutter(&e.path()));
        if extra || !self.top.exists() {
            bail!(
                "Files were added, renamed or removed next to \"{}\", so it cannot simply be saved \
                 back. Copy what you need somewhere else first.",
                self.name()
            );
        }
        let (dir, name) = split(&self.src)?;
        let tarred = strip_suffix(name, FOLDER_SUFFIX).is_some();
        let old = fs::metadata(&self.src)?;
        let items = scan(&self.top, progress)?;
        progress.start(format!("Encrypting {}", self.name()), total_size(&items));
        let tmp = temp_file(dir)?;
        let tmp = write_encrypted(tmp, &self.password, tarred, &items, progress)?;
        tmp.as_file().sync_all()?;
        progress.start(format!("Checking {}", self.name()), tmp.as_file().metadata()?.len());
        verify(File::open(tmp.path())?, &self.password, tarred, None, &items, progress)
            .context("The new copy did not pass its check. The encrypted file was left as it was")?;
        #[cfg(unix)]
        let _ = tmp.as_file().set_permissions(old.permissions());
        #[cfg(not(unix))]
        let _ = old;
        tmp.persist(&self.src)?;
        self.before = self.fingerprint(progress)?;
        Ok(())
    }

    /// Delete the readable copy. On failure the view is handed back, to try again.
    pub fn close(mut self) -> std::result::Result<(), (Box<Self>, io::Error)> {
        match self.clean() {
            Ok(()) => Ok(()),
            Err(e) => Err((Box::new(self), e)),
        }
    }

    fn clean(&mut self) -> io::Result<()> {
        if self.files().exists() {
            store::remove(&self.files())?;
        }
        // Windows cannot delete the lock file while it is open.
        self.lock = None;
        if self.dir.exists() {
            store::remove(&self.dir)?;
        }
        Ok(())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let _ = self.clean();
    }
}
