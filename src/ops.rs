//! Encrypt, decrypt, compress and extract. No user interface code lives here.
//!
//! Rules every operation follows:
//! * Results are built under a temporary name and renamed only once complete.
//! * Existing files are never overwritten; a " (2)" style name is used instead.
//! * Originals are deleted only on request, and only after the encrypted copy
//!   has been read back, decrypted and compared byte for byte.
//!
//! Encryption is the standard age format (https://age-encryption.org) with a
//! password, so files can also be opened with the official `age` tool.

use crate::store::{self, TEMP_PREFIX};
use age::secrecy::SecretString;
use anyhow::{Context, Result, anyhow, bail};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

mod pack;
mod pieces;
mod slips;
mod view;

pub use pack::{PackOptions, Style, join, measure, pack, split_file};
use pieces::Source;
pub use slips::try_slips;
pub use view::View;
pub use pieces::{Cut, MIN_PIECE, check_name, one_per_set, payload_name};

pub const FILE_SUFFIX: &str = ".age";
pub const FOLDER_SUFFIX: &str = ".folder.tgz.age";

/// The base name when the real one is hidden. The real name is stored inside.
const HIDDEN_NAME: &str = "Locked";

/// Cost of turning the password into a key: 2^18 needs 256 MiB and about a second.
/// Fixed, so a file made on a fast computer still opens on a slow one.
const WORK_FACTOR: u8 = if cfg!(test) { 10 } else { 18 };
const MAX_WORK_FACTOR: u8 = 22;

const CANCELLED: &str = "Cancelled";
const WRONG_PASSWORD: &str = "Wrong password";

pub fn is_wrong_password(e: &anyhow::Error) -> bool {
    e.root_cause().to_string() == WRONG_PASSWORD
}

#[derive(Default)]
pub struct Progress {
    pub cancel: AtomicBool,
    pub done: AtomicU64,
    pub total: AtomicU64,
    label: Mutex<String>,
}

impl Progress {
    pub fn label(&self) -> String {
        self.label.lock().unwrap().clone()
    }

    fn start(&self, label: String, total: u64) {
        *self.label.lock().unwrap() = label;
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
    }

    fn advance(&self, n: usize) -> io::Result<()> {
        self.done.fetch_add(n as u64, Relaxed);
        self.check()
    }

    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Relaxed) {
            return Err(io::Error::other(CANCELLED));
        }
        Ok(())
    }
}

/// Counts bytes read, and makes the read fail once the user has cancelled.
struct Tracked<'a, R> {
    inner: R,
    progress: &'a Progress,
}

impl<R: Read> Read for Tracked<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.progress.advance(n)?;
        Ok(n)
    }
}

impl<R: Seek> Seek for Tracked<'_, R> {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[derive(Debug)]
pub struct Done {
    pub path: PathBuf,
    /// The operation worked, but the user should know about this.
    pub warning: Option<String>,
}

// ---------------------------------------------------------------- names

fn lower_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

pub fn is_encrypted(path: &Path) -> bool {
    lower_name(path).ends_with(FILE_SUFFIX)
}

pub fn is_archive(path: &Path) -> bool {
    archive_suffix(&lower_name(path)).is_some()
}

fn archive_suffix(lower_name: &str) -> Option<&'static str> {
    [".zip", ".tar.gz", ".tgz", ".tar"]
        .into_iter()
        .find(|s| lower_name.ends_with(s) && lower_name.len() > s.len())
}

/// Remove an ASCII suffix, ignoring case, without mangling unusual names.
fn strip_suffix(name: &OsStr, suffix: &str) -> Option<OsString> {
    let bytes = name.as_encoded_bytes();
    let cut = bytes.len().checked_sub(suffix.len()).filter(|c| *c > 0)?;
    if !bytes[cut..].eq_ignore_ascii_case(suffix.as_bytes()) {
        return None;
    }
    // SAFETY: the split is directly before a non-empty ASCII (valid UTF-8) string.
    Some(unsafe { OsString::from_encoded_bytes_unchecked(bytes[..cut].to_vec()) })
}

fn with_suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut out = name.to_os_string();
    out.push(suffix);
    out
}

/// "report.pdf.age" -> "report (2).pdf.age"
fn numbered(name: &OsStr, n: u32, is_dir: bool) -> OsString {
    if is_dir {
        return with_suffix(name, &format!(" ({n})"));
    }
    for suffix in [FOLDER_SUFFIX, FILE_SUFFIX] {
        if let Some(stem) = strip_suffix(name, suffix) {
            return with_suffix(&numbered(&stem, n, suffix == FOLDER_SUFFIX), suffix);
        }
    }
    let path = Path::new(name);
    let mut out = with_suffix(path.file_stem().unwrap_or(name), &format!(" ({n})"));
    if let Some(ext) = path.extension() {
        out.push(".");
        out.push(ext);
    }
    out
}

/// First name in `dir` that is not taken.
fn free_path(dir: &Path, name: &OsStr, is_dir: bool) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    (2..)
        .map(|n| dir.join(numbered(name, n, is_dir)))
        .find(|p| fs::symlink_metadata(p).is_err())
        .unwrap()
}

fn split(path: &Path) -> Result<(&Path, &OsStr)> {
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => Ok((dir, name)),
        _ => bail!("A whole drive cannot be used here. Choose a file or folder inside it."),
    }
}

// ---------------------------------------------------------------- temp files

fn temp_file(dir: &Path) -> Result<tempfile::NamedTempFile> {
    let tmp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempfile_in(dir)
        .with_context(|| format!("Cannot write to {}", dir.display()))?;
    store::note(tmp.path());
    Ok(tmp)
}

fn temp_dir(dir: &Path) -> Result<tempfile::TempDir> {
    let tmp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempdir_in(dir)
        .with_context(|| format!("Cannot write to {}", dir.display()))?;
    store::note(tmp.path());
    Ok(tmp)
}

/// Flush to disk and give the finished file its real name.
fn publish(tmp: tempfile::NamedTempFile, dir: &Path, name: &OsStr) -> Result<PathBuf> {
    tmp.as_file().sync_all()?;
    let dest = free_path(dir, name, false);
    match tmp.persist_noclobber(&dest) {
        Ok(_) => {}
        // Some USB-stick file systems lack the "do not overwrite" rename.
        Err(e) if fs::symlink_metadata(&dest).is_err() => {
            e.file.persist(&dest)?;
        }
        Err(e) => return Err(e.error.into()),
    }
    Ok(dest)
}

/// Move a finished folder or file out of our temporary folder.
fn move_out(from: &Path, dir: &Path, name: &OsStr) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(from)?;
    let dest = free_path(dir, name, meta.is_dir());
    // Unix refuses to move a read-only folder, so unlock it for the move.
    #[cfg(unix)]
    let locked = {
        use std::os::unix::fs::PermissionsExt;
        let locked = meta.is_dir() && meta.permissions().mode() & 0o200 == 0;
        if locked {
            let mode = meta.permissions().mode() | 0o700;
            fs::set_permissions(from, fs::Permissions::from_mode(mode))?;
        }
        locked
    };
    fs::rename(from, &dest)?;
    #[cfg(unix)]
    if locked {
        fs::set_permissions(&dest, meta.permissions())?;
    }
    Ok(dest)
}

/// Best effort: carry the modified time and permissions over to the new file.
fn copy_meta(from: &fs::Metadata, to: &File) {
    if let Ok(time) = from.modified() {
        let _ = to.set_modified(time);
    }
    #[cfg(unix)]
    let _ = to.set_permissions(from.permissions());
}

// ---------------------------------------------------------------- scanning

enum Kind {
    Dir,
    File(u64),
    Link(PathBuf),
}

struct Item {
    abs: PathBuf,
    /// Path inside the archive, starting with the selected item's own name.
    rel: PathBuf,
    kind: Kind,
    meta: fs::Metadata,
}

/// List `root` and everything in it, parents before children. Links are not followed.
fn scan(root: &Path, progress: &Progress) -> Result<Vec<Item>> {
    let (_, name) = split(root)?;
    let mut items = Vec::new();
    let mut todo = vec![(root.to_path_buf(), PathBuf::from(name))];
    while let Some((abs, rel)) = todo.pop() {
        progress.check()?;
        let meta =
            fs::symlink_metadata(&abs).with_context(|| format!("Cannot read {}", abs.display()))?;
        let kind = if meta.is_symlink() {
            Kind::Link(fs::read_link(&abs)?)
        } else if meta.is_dir() {
            let list =
                fs::read_dir(&abs).with_context(|| format!("Cannot open {}", abs.display()))?;
            for entry in list {
                let entry = entry?;
                todo.push((entry.path(), rel.join(entry.file_name())));
            }
            Kind::Dir
        } else if meta.is_file() {
            Kind::File(meta.len())
        } else {
            bail!("{} is not a regular file or folder", abs.display());
        };
        items.push(Item { abs, rel, kind, meta });
    }
    Ok(items)
}

fn total_size(items: &[Item]) -> u64 {
    items
        .iter()
        .map(|i| if let Kind::File(n) = i.kind { n } else { 0 })
        .sum()
}

/// Reads a file that must stay exactly as long as it was when scanned.
struct ExactFile<'a> {
    file: Tracked<'a, File>,
    left: u64,
    path: &'a Path,
}

impl<'a> ExactFile<'a> {
    fn open(path: &'a Path, len: u64, progress: &'a Progress) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("Cannot open {}", path.display()))?;
        Ok(Self { file: Tracked { inner: file, progress }, left: len, path })
    }
}

impl Read for ExactFile<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.file.read(buf)? as u64;
        if n > self.left || (n == 0 && self.left > 0) {
            return Err(io::Error::other(format!(
                "{} changed while it was being read. Close it and try again.",
                self.path.display()
            )));
        }
        self.left -= n;
        Ok(n as usize)
    }
}

// ---------------------------------------------------------------- encrypt

/// With `hide_name` the result is called "Locked", and the real name goes inside.
pub fn encrypt(
    src: &Path,
    password: &SecretString,
    hide_name: bool,
    delete_original: bool,
    progress: &Progress,
) -> Result<Done> {
    let (dir, name) = split(src)?;
    let meta = fs::symlink_metadata(src)?;
    if meta.is_symlink() {
        bail!("This is only a link to another place. Go to the real file or folder and encrypt that.");
    }
    if is_encrypted(src) {
        bail!("Already encrypted");
    }
    let shown = name.to_string_lossy();
    progress.start(format!("Encrypting {shown}"), 0);

    let items = scan(src, progress)?;
    refuse_links_on_windows(&items)?;
    progress.start(format!("Encrypting {shown}"), total_size(&items));

    let tarred = meta.is_dir() || hide_name;
    let tmp = write_encrypted(temp_file(dir)?, password, tarred, &items, progress)?;
    copy_meta(&meta, tmp.as_file());

    if delete_original {
        tmp.as_file().sync_all()?;
        progress.start(format!("Checking {shown}"), tmp.as_file().metadata()?.len());
        verify(File::open(tmp.path())?, password, tarred, None, &items, progress)
            .context("The encrypted copy did not pass its check, so nothing was deleted")?;
    }
    let suffix = if tarred { FOLDER_SUFFIX } else { FILE_SUFFIX };
    let shown_name = if hide_name { OsStr::new(HIDDEN_NAME) } else { name };
    let path = publish(tmp, dir, &with_suffix(shown_name, suffix))?;
    let warning = delete_original.then(|| delete_items(&items)).flatten();
    Ok(Done { path, warning })
}

/// Fill `tmp` with one encrypted file, or with an archive that keeps names as well.
fn write_encrypted(
    tmp: tempfile::NamedTempFile,
    password: &SecretString,
    tarred: bool,
    items: &[Item],
    progress: &Progress,
) -> Result<tempfile::NamedTempFile> {
    let mut out = encryptor(password, BufWriter::with_capacity(1 << 20, tmp))?;
    match items {
        [Item { abs, kind: Kind::File(len), .. }] if !tarred => {
            io::copy(&mut ExactFile::open(abs, *len, progress)?, &mut out)?;
        }
        _ => {
            let gz = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
            out = write_tar(gz, None, items, progress)?.finish()?;
        }
    }
    Ok(out.finish()?.into_inner().map_err(|e| e.into_error())?)
}

fn refuse_links_on_windows(items: &[Item]) -> Result<()> {
    if cfg!(windows) && items.iter().any(|i| matches!(i.kind, Kind::Link(_))) {
        bail!("This contains links, which Windows may be unable to restore. Remove them first.");
    }
    Ok(())
}

fn encryptor<W: Write>(password: &SecretString, out: W) -> Result<age::stream::StreamWriter<W>> {
    let mut recipient = age::scrypt::Recipient::new(password.clone());
    recipient.set_work_factor(WORK_FACTOR);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))?;
    Ok(encryptor.wrap_output(out)?)
}

/// `wrap` adds an extra top folder that does not exist on disk.
fn write_tar<W: Write>(
    out: W,
    wrap: Option<&OsStr>,
    items: &[Item],
    progress: &Progress,
) -> Result<W> {
    let mut tar = tar::Builder::new(out);
    if let Some(name) = wrap {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Directory);
        header.set_mode(0o755);
        header.set_mtime(chrono::Utc::now().timestamp() as u64);
        header.set_size(0);
        tar.append_data(&mut header, name, io::empty())?;
    }
    for item in items {
        progress.check()?;
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&item.meta);
        // Who owned it is not worth recording, and may be private.
        header.set_uid(0);
        header.set_gid(0);
        match &item.kind {
            Kind::Dir => {
                header.set_size(0);
                tar.append_data(&mut header, &item.rel, io::empty())?;
            }
            Kind::Link(target) => {
                header.set_size(0);
                header.set_entry_type(tar::EntryType::Symlink);
                tar.append_link(&mut header, &item.rel, target)?;
            }
            Kind::File(len) => {
                header.set_size(*len);
                header.set_entry_type(tar::EntryType::Regular);
                let file = ExactFile::open(&item.abs, *len, progress)?;
                tar.append_data(&mut header, &item.rel, file)?;
            }
        }
    }
    Ok(tar.into_inner()?)
}

/// Decrypt `encrypted` in memory and compare it with the originals on disk.
fn verify(
    encrypted: impl Read,
    password: &SecretString,
    tarred: bool,
    wrap: Option<&OsStr>,
    items: &[Item],
    progress: &Progress,
) -> Result<()> {
    let mut plain = open_encrypted(encrypted, password, progress)?;
    if let ([Item { abs, kind: Kind::File(_), .. }], false) = (items, tarred) {
        return same_content(&mut plain, abs);
    }
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(plain));
    let mut expected = items.iter();
    for entry in tar.entries()?.skip(usize::from(wrap.is_some())) {
        let mut entry = entry?;
        let item = expected.next().ok_or_else(|| anyhow!("unexpected extra entry"))?;
        if entry.path()?.as_ref() != item.rel {
            bail!("{} is out of place", item.rel.display());
        }
        match &item.kind {
            Kind::Dir if entry.header().entry_type().is_dir() => {}
            Kind::File(_) if entry.header().entry_type().is_file() => {
                same_content(&mut entry, &item.abs)?
            }
            Kind::Link(target) if entry.link_name()?.as_deref() == Some(target) => {}
            _ => bail!("{} was stored incorrectly", item.rel.display()),
        }
    }
    if expected.next().is_some() {
        bail!("some files are missing");
    }
    drain(tar)
}

fn same_content(stored: &mut impl Read, original: &Path) -> Result<()> {
    let mut disk = File::open(original)?;
    let (mut a, mut b) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let n = read_full(stored, &mut a)?;
        let m = read_full(&mut disk, &mut b)?;
        if a[..n] != b[..m] {
            bail!("{} does not match", original.display());
        }
        if n == 0 {
            return Ok(());
        }
    }
}

fn read_full(src: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match src.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Delete exactly what was verified. Anything added since then is left alone.
fn delete_items(items: &[Item]) -> Option<String> {
    let mut failed = Vec::new();
    for item in items.iter().rev() {
        let result = match item.kind {
            Kind::Dir => fs::remove_dir(&item.abs),
            _ => fs::remove_file(&item.abs),
        };
        if let Err(e) = result {
            failed.push(format!("{}: {e}", item.abs.display()));
        }
    }
    let first = failed.first()?;
    Some(format!(
        "Encrypted, but {} original item(s) could NOT be deleted and are still readable. {first}",
        failed.len()
    ))
}

// ---------------------------------------------------------------- decrypt

fn open_encrypted<R: Read>(
    input: R,
    password: &SecretString,
    progress: &Progress,
) -> Result<impl Read> {
    use age::DecryptError as E;
    let explain = |e: E| match e {
        E::DecryptionFailed | E::KeyDecryptionFailed | E::NoMatchingKeys => anyhow!(WRONG_PASSWORD),
        E::InvalidMac => anyhow!("The file is damaged or has been altered"),
        E::InvalidHeader | E::UnknownFormat => anyhow!("This is not a valid encrypted file"),
        E::ExcessiveWork { .. } => anyhow!("This file demands an unreasonable amount of memory to open"),
        E::Io(e) => e.into(),
        other => anyhow!("{other}"),
    };
    let input = Tracked { inner: input, progress };
    let decryptor =
        age::Decryptor::new_buffered(BufReader::with_capacity(1 << 20, input)).map_err(explain)?;
    if !decryptor.is_scrypt() {
        bail!("This file was encrypted with a key file, not a password");
    }
    let mut identity = age::scrypt::Identity::new(password.clone());
    identity.set_max_work_factor(MAX_WORK_FACTOR);
    decryptor
        .decrypt(std::iter::once(&identity as &dyn age::Identity))
        .map_err(explain)
}

/// Read to the very end, so that a cut-off file is noticed.
fn drain<R: Read>(tar: tar::Archive<flate2::read::GzDecoder<R>>) -> Result<()> {
    let mut gz = tar.into_inner();
    io::copy(&mut gz, &mut io::sink())?;
    io::copy(&mut gz.into_inner(), &mut io::sink())?;
    Ok(())
}

pub fn decrypt(
    src: &Path,
    password: &SecretString,
    delete_encrypted: bool,
    progress: &Progress,
) -> Result<Done> {
    decrypt_to(src, password, delete_encrypted, split(src)?.0, progress)
}

fn decrypt_to(
    src: &Path,
    password: &SecretString,
    delete_encrypted: bool,
    dir: &Path,
    progress: &Progress,
) -> Result<Done> {
    let meta = fs::metadata(src)?;
    let source = Source::open(src)?;
    source.check(progress)?;
    let name = source.name.as_os_str();
    progress.start(format!("Decrypting {}", name.to_string_lossy()), source.len());
    let mut plain = open_encrypted(source.reader(), password, progress)?;

    let path = if strip_suffix(name, FOLDER_SUFFIX).is_some() {
        let tmp = temp_dir(dir)?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(plain));
        tar.unpack(tmp.path()).map_err(root_cause)?;
        drain(tar)?;
        let mut tops = fs::read_dir(tmp.path())?.collect::<io::Result<Vec<_>>>()?;
        let (Some(top), true) = (tops.pop(), tops.is_empty()) else {
            bail!("This encrypted folder has an unexpected layout");
        };
        if delete_encrypted {
            flush_tree(&top.path(), progress)?;
        }
        move_out(&top.path(), dir, &top.file_name())?
    } else {
        let name = strip_suffix(name, FILE_SUFFIX)
            .ok_or_else(|| anyhow!("The name does not end in {FILE_SUFFIX}"))?;
        let mut tmp = temp_file(dir)?;
        io::copy(&mut plain, &mut tmp)?;
        copy_meta(&meta, tmp.as_file());
        publish(tmp, dir, &name)?
    };
    let warning = delete_encrypted
        .then(|| source.files.iter().filter_map(|f| fs::remove_file(f).err()).next())
        .flatten()
        .map(|e| format!("Decrypted, but the encrypted copy could not be deleted: {e}"));
    Ok(Done { path, warning })
}

/// Make sure restored files are really on disk before the encrypted copy goes away.
fn flush_tree(root: &Path, progress: &Progress) -> Result<()> {
    for item in scan(root, progress)? {
        if matches!(item.kind, Kind::File(_)) {
            // Windows only flushes files opened for writing; read-only ones are skipped.
            let file = if cfg!(windows) {
                fs::OpenOptions::new().write(true).open(&item.abs)
            } else {
                File::open(&item.abs)
            };
            if let Ok(file) = file {
                file.sync_all()?;
            }
        }
    }
    Ok(())
}

/// The tar library wraps errors in its own; show the one that matters.
fn root_cause(e: io::Error) -> anyhow::Error {
    let e = anyhow::Error::from(e);
    match e.root_cause().to_string() {
        msg if msg == CANCELLED => anyhow!(msg),
        _ => e,
    }
}

// ---------------------------------------------------------------- compress

fn skipped_links(n: usize) -> Option<String> {
    (n > 0).then(|| format!("{n} link(s) were left out"))
}

fn zip_entry_name(rel: &Path) -> Result<String> {
    let parts: Option<Vec<&str>> = rel.iter().map(|p| p.to_str()).collect();
    Ok(parts
        .ok_or_else(|| anyhow!("{} has a name that zip files cannot store", rel.display()))?
        .join("/"))
}

pub fn extract(src: &Path, progress: &Progress) -> Result<Done> {
    let (dir, _) = split(src)?;
    let source = Source::open(src)?;
    let name = source.name.as_os_str();
    let suffix = archive_suffix(&lower_name(Path::new(name)))
        .ok_or_else(|| anyhow!("Not a known archive type"))?;
    let base = strip_suffix(name, suffix).unwrap();
    source.check(progress)?;
    progress.start(format!("Extracting {}", name.to_string_lossy()), source.len());

    let tmp = temp_dir(dir)?;
    let out = tmp.path().join("out");
    fs::create_dir(&out)?;
    let input = Tracked { inner: BufReader::with_capacity(1 << 20, source.reader()), progress };
    let mut skipped = 0;
    match suffix {
        ".zip" => skipped = unzip(input, &out, progress)?,
        ".tar" => tar::Archive::new(input).unpack(&out).map_err(root_cause)?,
        _ => {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(input));
            tar.unpack(&out).map_err(root_cause)?;
            drain(tar)?;
        }
    }
    // Photos.zip that only holds a "Photos" folder should not become Photos/Photos.
    let inner = out.join(&base);
    let only_inner = fs::read_dir(&out)?.count() == 1
        && fs::symlink_metadata(&inner).is_ok_and(|m| m.is_dir());
    let path = move_out(if only_inner { &inner } else { &out }, dir, &base)?;
    Ok(Done { path, warning: skipped_links(skipped) })
}

fn unzip(input: impl Read + Seek, out: &Path, progress: &Progress) -> Result<usize> {
    let mut zip = zip::ZipArchive::new(input)?;
    let mut skipped = 0;
    let mut dir_times = Vec::new();
    for i in 0..zip.len() {
        progress.check()?;
        if zip.by_index_raw(i)?.encrypted() {
            bail!("Password-protected zip files are not supported");
        }
        let mut entry = zip.by_index(i)?;
        // Refuses names such as "../../somewhere" that would land outside the folder.
        let rel = entry
            .enclosed_name()
            .ok_or_else(|| anyhow!("The archive contains an unsafe file name, so it was not extracted"))?;
        if entry.is_symlink() {
            skipped += 1;
            continue;
        }
        let dest = out.join(rel);
        let modified = entry.last_modified().and_then(|t| {
            let naive = chrono::NaiveDateTime::try_from(t).ok()?;
            Some(naive.and_local_timezone(chrono::Local).earliest()?.into())
        });
        if entry.is_dir() {
            fs::create_dir_all(&dest)?;
            dir_times.push((dest, modified));
            continue;
        }
        fs::create_dir_all(dest.parent().unwrap())?;
        let mut file = File::create(&dest)?;
        // Checking for cancel per block matters: a small zip can expand enormously.
        let mut buf = vec![0; 1 << 16];
        loop {
            let n = read_full(&mut entry, &mut buf)?;
            if n == 0 {
                break;
            }
            progress.check()?;
            file.write_all(&buf[..n])?;
        }
        if let Some(time) = modified {
            let _ = file.set_modified(time);
        }
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode().filter(|m| m & 0o777 != 0) {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(mode & 0o777 | 0o600));
        }
    }
    for (dir, time) in dir_times.into_iter().rev() {
        if let (Some(time), Ok(handle)) = (time, File::open(&dir)) {
            let _ = handle.set_modified(time);
        }
    }
    Ok(skipped)
}

#[cfg(test)]
mod tests;
