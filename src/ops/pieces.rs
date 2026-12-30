//! Cutting one stream into pieces, and reading pieces back as one stream.
//!
//! Two kinds of piece:
//! * Numbered (`Photos.zip.001`): plain cuts that any tool can join, plus a small
//!   checklist text file that lets us notice missing or damaged pieces.
//! * Rasher (`Photos.part01of12.rasher`): every piece starts with a header that
//!   holds its part of the checklist. Only this program reads them. That is a
//!   convenience, not protection; protection comes from the password.

use super::*;
use sha2::{Digest, Sha256};

pub const RASHER_SUFFIX: &str = ".rasher";
const CHECKLIST_SUFFIX: &str = ".checklist.txt";
const MAGIC: &[u8; 8] = b"RASHERC1";
const HEADER: usize = 512;
const HEADER_SUM: usize = HEADER - 32;
const MAX_PIECES: u64 = 9999;
/// Anything smaller is surely a mistake, and leaves no room for the header.
pub const MIN_PIECE: u64 = 1024;

pub type Hash = [u8; 32];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cut {
    Numbered,
    Rasher,
}

fn sha(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

pub fn hash_reader(mut src: impl Read, progress: &Progress) -> io::Result<(Hash, u64)> {
    let (mut hasher, mut buf, mut len) = (Sha256::new(), vec![0; 1 << 16], 0);
    loop {
        let n = read_full(&mut src, &mut buf)?;
        if n == 0 {
            return Ok((hasher.finalize().into(), len));
        }
        progress.advance(n)?;
        hasher.update(&buf[..n]);
        len += n as u64;
    }
}

// ---------------------------------------------------------------- header

struct Header {
    /// Identifies the whole set: a hash of the name and every piece's hash.
    set: Hash,
    index: u32,
    total: u32,
    len: u64,
    hash: Hash,
    name: String,
}

fn set_id(name: &str, hashes: impl Iterator<Item = Hash>) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(sha(name.as_bytes()));
    hashes.for_each(|h| hasher.update(h));
    hasher.finalize().into()
}

impl Header {
    fn encode(&self) -> [u8; HEADER] {
        let mut out = [0; HEADER];
        let name = self.name.as_bytes();
        let fields: [&[u8]; 8] = [
            MAGIC,
            &self.set,
            &self.index.to_le_bytes(),
            &self.total.to_le_bytes(),
            &self.len.to_le_bytes(),
            &self.hash,
            &(name.len() as u16).to_le_bytes(),
            name,
        ];
        let mut at = 0;
        for field in fields {
            out[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        }
        let sum = sha(&out[..HEADER_SUM]);
        out[HEADER_SUM..].copy_from_slice(&sum);
        out
    }

    fn read(path: &Path) -> Result<Self> {
        let mut raw = [0; HEADER];
        let full = File::open(path)?.read_exact(&mut raw);
        if full.is_err() || &raw[..8] != MAGIC || sha(&raw[..HEADER_SUM]) != raw[HEADER_SUM..] {
            bail!("{} is not a Rasher Crypt file, or is damaged", path.display());
        }
        let name_len = u16::from_le_bytes(raw[88..90].try_into()?) as usize;
        let name = raw[90..HEADER_SUM].get(..name_len).unwrap_or_default();
        let name = String::from_utf8(name.to_vec())?;
        // The name comes from the file, so it must not be able to point elsewhere.
        check_name(&name)?;
        let header = Header {
            set: raw[8..40].try_into()?,
            index: u32::from_le_bytes(raw[40..44].try_into()?),
            total: u32::from_le_bytes(raw[44..48].try_into()?),
            len: u64::from_le_bytes(raw[48..56].try_into()?),
            hash: raw[56..88].try_into()?,
            name,
        };
        if header.index == 0 || header.index > header.total || header.total as u64 > MAX_PIECES {
            bail!("{} is damaged", path.display());
        }
        Ok(header)
    }
}

/// A plain file name that is valid on Linux, Windows and macOS alike.
pub fn check_name(name: &str) -> Result<()> {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    if name.trim().is_empty() || name.chars().any(bad) || name.ends_with(['.', ' ']) {
        bail!("That name cannot be used. Avoid / \\ : * ? \" < > | and a dot or space at the end.");
    }
    if name.len() > 200 {
        bail!("That name is too long");
    }
    Ok(())
}

// ---------------------------------------------------------------- writing

/// Writes a stream across files called 1, 2, 3... in `dir`, each at most `size` bytes.
/// Can seek, because zip files go back to fill in sizes.
pub struct SplitWriter {
    dir: PathBuf,
    /// Bytes left free at the start of each piece for its header.
    head: u64,
    room: u64,
    pos: u64,
    len: u64,
    current: Option<(u64, File)>,
}

impl SplitWriter {
    pub fn new(dir: &Path, size: Option<u64>, cut: Cut) -> Result<Self> {
        let head = if cut == Cut::Rasher { HEADER as u64 } else { 0 };
        let size = size.unwrap_or(u64::MAX);
        if size < MIN_PIECE {
            bail!("The pieces are too small");
        }
        Ok(Self { dir: dir.into(), head, room: size - head, pos: 0, len: 0, current: None })
    }

    fn count(&self) -> u64 {
        self.len.div_ceil(self.room).max(1)
    }
}

impl Write for SplitWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let (index, offset) = (self.pos / self.room, self.pos % self.room);
        if index >= MAX_PIECES {
            return Err(io::Error::other(format!(
                "This would make more than {MAX_PIECES} pieces. Choose a larger size."
            )));
        }
        if self.current.as_ref().is_none_or(|(i, _)| *i != index) {
            let path = self.dir.join((index + 1).to_string());
            let file = File::options().write(true).create(true).truncate(false).open(path)?;
            self.current = Some((index, file));
        }
        let file = &mut self.current.as_mut().unwrap().1;
        file.seek(io::SeekFrom::Start(self.head + offset))?;
        let n = file.write(&buf[..buf.len().min((self.room - offset).min(1 << 30) as usize)])?;
        self.pos += n as u64;
        self.len = self.len.max(self.pos);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn seek_to(pos: io::SeekFrom, current: u64, len: u64) -> io::Result<u64> {
    match pos {
        io::SeekFrom::Start(n) => Some(n),
        io::SeekFrom::Current(d) => current.checked_add_signed(d),
        io::SeekFrom::End(d) => len.checked_add_signed(d),
    }
    .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

impl Seek for SplitWriter {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.pos = seek_to(pos, self.pos, self.len)?;
        Ok(self.pos)
    }
}

/// Turn the raw pieces into their final form. `name` is what joining gives back;
/// `label` is used in the pieces' own names. Returns the first piece's path.
pub fn finish(
    writer: SplitWriter,
    cut: Cut,
    label: &OsStr,
    name: &OsStr,
    progress: &Progress,
) -> Result<PathBuf> {
    let (dir, count, len) = (writer.dir.clone(), writer.count(), writer.len);
    drop(writer);
    let raw = |i: u64| dir.join(i.to_string());
    if len == 0 {
        File::create(raw(1))?;
    }
    let width = count.to_string().len();
    if cut == Cut::Numbered && count == 1 {
        let path = dir.join(name);
        fs::rename(raw(1), &path)?;
        sync(&path)?;
        return Ok(path);
    }

    progress.start(format!("Finishing {}", name.to_string_lossy()), len);
    let head = if cut == Cut::Rasher { HEADER as u64 } else { 0 };
    let mut parts = Vec::new();
    for i in 1..=count {
        let mut file = File::options().read(true).write(true).open(raw(i))?;
        if len == 0 {
            file.set_len(head)?;
        }
        file.seek(io::SeekFrom::Start(head))?;
        parts.push(hash_reader(&mut file, progress)?);
    }

    let mut first = None;
    let text = name.to_str().ok_or_else(|| anyhow!("The name has characters that cannot be stored"));
    let set = match cut {
        Cut::Rasher => set_id(text.as_ref().map_err(|e| anyhow!("{e}"))?, parts.iter().map(|p| p.0)),
        Cut::Numbered => [0; 32],
    };
    let mut checklist = Vec::new();
    for (i, (hash, len)) in (1..=count).zip(parts) {
        let path = match cut {
            Cut::Numbered => {
                let piece = with_suffix(name, &format!(".{i:0w$}", w = width.max(3)));
                checklist.extend_from_slice(hex(&hash).as_bytes());
                checklist.extend_from_slice(b"  ");
                checklist.extend_from_slice(piece.as_encoded_bytes());
                checklist.push(b'\n');
                dir.join(piece)
            }
            Cut::Rasher => {
                let header = Header {
                    set,
                    index: i as u32,
                    total: count as u32,
                    len,
                    hash,
                    name: text.as_ref().unwrap().to_string(),
                };
                File::options().write(true).open(raw(i))?.write_all(&header.encode())?;
                dir.join(match count {
                    1 => with_suffix(label, RASHER_SUFFIX),
                    _ => with_suffix(label, &format!(".part{i:0width$}of{count}{RASHER_SUFFIX}")),
                })
            }
        };
        fs::rename(raw(i), &path)?;
        sync(&path)?;
        first.get_or_insert(path);
    }
    if cut == Cut::Numbered {
        let shown = name.to_string_lossy();
        let mut out = format!(
            "# Rasher Crypt checklist: {shown} was cut into {count} pieces.\n\
             # To put it back together, keep all pieces and this file in one folder, then\n\
             # choose Join in Rasher Crypt. Without Rasher Crypt:\n\
             #   Windows: open the .001 piece with 7-Zip\n\
             #   Linux and Mac: cat \"{shown}\".[0-9]* > \"{shown}\"\n"
        )
        .into_bytes();
        out.extend(checklist);
        fs::write(dir.join(with_suffix(name, CHECKLIST_SUFFIX)), out)?;
    }
    Ok(first.unwrap())
}

fn sync(path: &Path) -> io::Result<()> {
    File::options().write(true).open(path)?.sync_all()
}

fn hex(hash: &Hash) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------- recognising

/// "Photos.zip.003" -> ("Photos.zip", 3 digits), if it really belongs to a set.
fn numbered_base(path: &Path) -> Option<(PathBuf, usize)> {
    let digits = path.extension()?.to_str()?;
    if !(3..=4).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let base = path.with_file_name(strip_suffix(path.file_name()?, &format!(".{digits}"))?);
    let known = piece_path(&base, digits.len(), 1).is_file() || checklist_path(&base).is_file();
    known.then_some((base, digits.len()))
}

fn piece_path(base: &Path, width: usize, i: usize) -> PathBuf {
    base.with_file_name(with_suffix(base.file_name().unwrap(), &format!(".{i:0width$}")))
}

fn checklist_path(base: &Path) -> PathBuf {
    base.with_file_name(with_suffix(base.file_name().unwrap(), CHECKLIST_SUFFIX))
}

fn is_rasher(path: &Path) -> bool {
    lower_name(path).ends_with(RASHER_SUFFIX)
}

/// If this file is a piece, the name of what the pieces join into.
pub fn payload_name(path: &Path) -> Option<OsString> {
    if is_rasher(path) {
        return Header::read(path).ok().map(|h| h.name.into());
    }
    numbered_base(path)?.0.file_name().map(Into::into)
}

/// Of several pieces of one set, keep only the first.
pub fn one_per_set(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    paths
        .into_iter()
        .filter(|p| {
            let key = match (is_rasher(p), numbered_base(p)) {
                (true, _) => Header::read(p).map_or_else(|_| p.clone(), |h| hex(&h.set).into()),
                (_, Some((base, _))) => base,
                _ => p.clone(),
            };
            seen.insert(key)
        })
        .collect()
}

// ---------------------------------------------------------------- reading

struct Part {
    path: PathBuf,
    skip: u64,
    len: u64,
    hash: Option<Hash>,
}

/// An ordinary file, or a whole set of pieces standing in for one.
pub struct Source {
    pub name: OsString,
    /// Everything on disk that makes it up, for deleting afterwards.
    pub files: Vec<PathBuf>,
    pub is_pieces: bool,
    /// False when nothing tells us how many pieces there should be.
    pub count_known: bool,
    parts: Vec<Part>,
}

fn missing(gone: &[usize], total: usize) -> Result<()> {
    let list: Vec<_> = gone.iter().take(10).map(|i| i.to_string()).collect();
    match gone {
        [] => Ok(()),
        [one] => bail!("Piece {one} of {total} is missing"),
        _ => bail!("{} of {total} pieces are missing: {}{}", gone.len(), list.join(", "),
            if gone.len() > 10 { "..." } else { "" }),
    }
}

impl Source {
    /// Find all pieces belonging with `path`, which may be any one of them.
    pub fn open(path: &Path) -> Result<Self> {
        if is_rasher(path) {
            return Self::open_rasher(path);
        }
        if let Some((base, width)) = numbered_base(path) {
            return Self::open_numbered(&base, width);
        }
        let part = Part { path: path.into(), skip: 0, len: fs::metadata(path)?.len(), hash: None };
        Ok(Self {
            name: split(path)?.1.into(),
            files: vec![path.into()],
            is_pieces: false,
            count_known: true,
            parts: vec![part],
        })
    }

    fn open_numbered(base: &Path, width: usize) -> Result<Self> {
        let checklist = checklist_path(base);
        let mut hashes = Vec::new();
        if let Ok(text) = fs::read(&checklist) {
            for line in text.split(|b| *b == b'\n').filter(|l| l.len() > 66 && l[0] != b'#') {
                // Only the order and hash are used. Names in the file are not trusted.
                let hex = std::str::from_utf8(&line[..64]).unwrap_or_default();
                let hash: Option<Vec<u8>> = (0..32)
                    .map(|i| hex.get(i * 2..i * 2 + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
                    .collect();
                match hash.and_then(|h| Hash::try_from(h).ok()) {
                    Some(hash) => hashes.push(hash),
                    None => bail!("The checklist {} is damaged", checklist.display()),
                }
            }
        }
        let count_known = !hashes.is_empty();
        let total = if count_known {
            hashes.len()
        } else {
            (1..=MAX_PIECES as usize).rev().find(|i| piece_path(base, width, *i).is_file()).unwrap_or(0)
        };
        let gone: Vec<_> = (1..=total).filter(|i| !piece_path(base, width, *i).is_file()).collect();
        missing(&gone, total)?;
        let parts = (1..=total)
            .map(|i| {
                let path = piece_path(base, width, i);
                let len = fs::metadata(&path)?.len();
                Ok(Part { path, skip: 0, len, hash: hashes.get(i - 1).copied() })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut files: Vec<_> = parts.iter().map(|p| p.path.clone()).collect();
        if count_known {
            files.push(checklist);
        }
        Ok(Self { name: split(base)?.1.into(), files, is_pieces: true, count_known, parts })
    }

    fn open_rasher(path: &Path) -> Result<Self> {
        let wanted = Header::read(path)?;
        let total = wanted.total as usize;
        // Found by what is inside them, so renamed pieces are fine.
        let mut found: Vec<Option<(PathBuf, Header)>> = (0..total).map(|_| None).collect();
        found[wanted.index as usize - 1] = Some((path.into(), Header::read(path)?));
        if total > 1 {
            for entry in fs::read_dir(split(path)?.0)?.flatten() {
                let path = entry.path();
                if !is_rasher(&path) {
                    continue;
                }
                if let Ok(h) = Header::read(&path)
                    && h.set == wanted.set
                    && h.total == wanted.total
                {
                    found[h.index as usize - 1].get_or_insert((path, h));
                }
            }
        }
        let gone: Vec<_> = (1..=total).filter(|i| found[i - 1].is_none()).collect();
        missing(&gone, total)?;
        let found: Vec<_> = found.into_iter().flatten().collect();
        if set_id(&wanted.name, found.iter().map(|(_, h)| h.hash)) != wanted.set {
            bail!("These pieces do not belong together");
        }
        let mut parts = Vec::new();
        for (path, h) in found {
            if fs::metadata(&path)?.len() != h.len + HEADER as u64 {
                bail!("Piece {} of {total} is damaged or incomplete", h.index);
            }
            parts.push(Part { path, skip: HEADER as u64, len: h.len, hash: Some(h.hash) });
        }
        Ok(Self {
            name: wanted.name.into(),
            files: parts.iter().map(|p| p.path.clone()).collect(),
            is_pieces: true,
            count_known: true,
            parts,
        })
    }

    pub fn len(&self) -> u64 {
        self.parts.iter().map(|p| p.len).sum()
    }

    /// Compare every piece with the checklist, so we can say which one is bad.
    pub fn check(&self, progress: &Progress) -> Result<()> {
        if self.parts.iter().all(|p| p.hash.is_none()) {
            return Ok(());
        }
        progress.start(format!("Checking pieces of {}", self.name.to_string_lossy()), self.len());
        let mut bad = Vec::new();
        for (i, part) in self.parts.iter().enumerate() {
            let mut file = File::open(&part.path)?;
            file.seek(io::SeekFrom::Start(part.skip))?;
            if part.hash != Some(hash_reader(file, progress)?.0) {
                bad.push((i + 1).to_string());
            }
        }
        if !bad.is_empty() {
            bail!(
                "Damaged piece(s): {} of {}. Get a fresh copy of just those and try again.",
                bad.join(", "),
                self.parts.len()
            );
        }
        Ok(())
    }

    pub fn reader(&self) -> SourceReader<'_> {
        SourceReader { parts: &self.parts, len: self.len(), pos: 0, current: None }
    }
}

pub struct SourceReader<'a> {
    parts: &'a [Part],
    len: u64,
    pos: u64,
    current: Option<(usize, File)>,
}

impl Read for SourceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut offset = self.pos;
        for (i, part) in self.parts.iter().enumerate() {
            if offset >= part.len {
                offset -= part.len;
                continue;
            }
            if self.current.as_ref().is_none_or(|(c, _)| *c != i) {
                self.current = Some((i, File::open(&part.path)?));
            }
            let file = &mut self.current.as_mut().unwrap().1;
            file.seek(io::SeekFrom::Start(part.skip + offset))?;
            let want = buf.len().min((part.len - offset).min(1 << 30) as usize);
            let n = file.read(&mut buf[..want])?;
            if n == 0 && want > 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.pos += n as u64;
            return Ok(n);
        }
        Ok(0)
    }
}

impl Seek for SourceReader<'_> {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.pos = seek_to(pos, self.pos, self.len)?;
        Ok(self.pos)
    }
}
