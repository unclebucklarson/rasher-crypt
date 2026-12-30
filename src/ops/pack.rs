//! Compress with options (name, piece size, password), split and join.

use super::pieces::*;
use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    /// Several zip files that each open on their own.
    Separate,
    /// One archive, cut into plain numbered pieces.
    Numbered,
    /// One archive in pieces only Rasher Crypt can read.
    Rasher,
}

pub struct PackOptions {
    pub name: String,
    pub piece: Option<u64>,
    pub style: Style,
    pub password: Option<SecretString>,
    pub delete: bool,
}

/// Total size of what would be packed, for estimating the number of pieces.
pub fn measure(sources: &[PathBuf]) -> Option<u64> {
    let mut sum = 0;
    for src in sources {
        sum += total_size(&scan(src, &Progress::default()).ok()?);
    }
    Some(sum)
}

pub fn pack(sources: &[PathBuf], o: &PackOptions, progress: &Progress) -> Result<Done> {
    let first = sources.first().ok_or_else(|| anyhow!("Nothing selected"))?;
    let (dir, _) = split(first)?;
    check_name(&o.name)?;
    let label = OsStr::new(&o.name);
    progress.start(format!("Reading {}", o.name), 0);
    let mut items = Vec::new();
    for src in sources {
        items.extend(scan(src, progress)?);
    }
    let links = items.iter().filter(|i| matches!(i.kind, Kind::Link(_))).count();
    let mut warnings: Vec<String> = Vec::new();

    let tmp = temp_dir(dir)?;
    let out = tmp.path().join("out");
    fs::create_dir(&out)?;
    let cut = if o.style == Style::Rasher { Cut::Rasher } else { Cut::Numbered };

    if let Some(password) = &o.password {
        if sources.iter().any(|s| s.is_symlink()) {
            bail!("The selection includes a link to another place. Go to the real file or folder instead.");
        }
        refuse_links_on_windows(&items)?;
        // One folder keeps its own name inside; anything else goes in a folder named by the user.
        let wrap = (sources.len() > 1 || !first.is_dir()).then_some(label);
        if let Some(top) = wrap {
            items.iter_mut().for_each(|i| i.rel = Path::new(top).join(&i.rel));
        }
        progress.start(format!("Encrypting {}", o.name), total_size(&items));
        let split = BufWriter::with_capacity(1 << 20, SplitWriter::new(&out, o.piece, cut)?);
        let gz = flate2::write::GzEncoder::new(encryptor(password, split)?, flate2::Compression::fast());
        let split = write_tar(gz, wrap, &items, progress)?.finish()?.finish()?;
        let writer = split.into_inner().map_err(|e| e.into_error())?;
        let made = finish(writer, cut, label, &with_suffix(label, FOLDER_SUFFIX), progress)?;
        if o.delete {
            let source = Source::open(&made)?;
            progress.start(format!("Checking {}", o.name), source.len());
            verify(source.reader(), password, true, wrap, &items, progress).context(NOT_DELETED)?;
        }
    } else {
        let mut bins = None;
        if let (Style::Separate, Some(limit)) = (o.style, o.piece) {
            bins = plan_bins(&items, limit, progress)?;
            if bins.is_none() {
                warnings.push(
                    "At least one file is larger than the chosen size, so numbered pieces were made \
                     instead of separate zips. All of them are needed to open it."
                        .into(),
                );
            }
        }
        progress.start(format!("Compressing {}", o.name), total_size(&items));
        if let Some(bins) = &bins {
            let width = bins.len().to_string().len();
            for (n, bin) in bins.iter().enumerate() {
                let suffix = match bins.len() {
                    1 => ".zip".into(),
                    _ => format!("-{:0width$}.zip", n + 1),
                };
                let file = File::create_new(out.join(with_suffix(label, &suffix)))?;
                let mut zip = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, file));
                for &i in bin {
                    zip_item(&mut zip, &items[i], progress)?;
                }
                let file = zip.finish()?.into_inner().map_err(|e| e.into_error())?;
                file.sync_all()?;
                if file.metadata()?.len() > o.piece.unwrap() {
                    bail!("A zip came out larger than planned. Nothing was saved.");
                }
            }
        } else {
            let split = SplitWriter::new(&out, o.piece, cut)?;
            let mut zip = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, split));
            for item in &items {
                zip_item(&mut zip, item, progress)?;
            }
            let writer = zip.finish()?.into_inner().map_err(|e| e.into_error())?;
            finish(writer, cut, label, &with_suffix(label, ".zip"), progress)?;
        }
        if o.delete && links == 0 {
            verify_zips(&out, &items, progress).context(NOT_DELETED)?;
        }
        if links > 0 {
            warnings.push(format!("{links} link(s) were left out"));
        }
    }

    share_like_source(&out, &items[0].meta)?;
    let path = publish_all(&out, dir, &o.name)?;
    if o.delete {
        if o.password.is_none() && links > 0 {
            warnings.push("The originals were NOT deleted, because of the links".into());
        } else {
            warnings.extend(delete_items(&items));
        }
    }
    Ok(Done { path, warning: join_warnings(warnings) })
}

const NOT_DELETED: &str = "The new copy did not pass its check, so nothing was saved or deleted";

fn join_warnings(warnings: Vec<String>) -> Option<String> {
    (!warnings.is_empty()).then(|| warnings.join(". "))
}

/// New files should be as private as what went into them, and no more.
fn share_like_source(out: &Path, meta: &fs::Metadata) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o666 | 0o600;
        for entry in fs::read_dir(out)? {
            fs::set_permissions(entry?.path(), fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (out, meta);
    Ok(())
}

/// A single result goes next to the source; several go in a folder of their own.
fn publish_all(out: &Path, dir: &Path, label: &str) -> Result<PathBuf> {
    let mut made = fs::read_dir(out)?.collect::<io::Result<Vec<_>>>()?;
    if made.len() == 1 {
        let one = made.pop().unwrap();
        return move_out(&one.path(), dir, &one.file_name());
    }
    move_out(out, dir, OsStr::new(&format!("{label} pieces")))
}

fn zip_item<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    item: &Item,
    progress: &Progress,
) -> Result<()> {
    progress.check()?;
    let entry = zip_entry_name(&item.rel)?;
    let mut options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    if let Some(time) = item.meta.modified().ok().and_then(|t| {
        let local = chrono::DateTime::<chrono::Local>::from(t).naive_local();
        zip::DateTime::try_from(local).ok()
    }) {
        options = options.last_modified_time(time);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        options = options.unix_permissions(item.meta.permissions().mode() & 0o777);
    }
    match item.kind {
        Kind::Link(_) => {}
        Kind::Dir => zip.add_directory(entry, options)?,
        Kind::File(len) => {
            zip.start_file(entry, options.large_file(len >= 0xF000_0000))?;
            io::copy(&mut ExactFile::open(&item.abs, len, progress)?, zip)?;
        }
    }
    Ok(())
}

/// Share the items out over zips no larger than `limit`. None if one item cannot fit.
/// Each file is compressed once just to measure it, so the sizes are not guesses.
fn plan_bins(items: &[Item], limit: u64, progress: &Progress) -> Result<Option<Vec<Vec<usize>>>> {
    progress.start("Planning the pieces".into(), total_size(items));
    let parents: HashSet<&Path> = items.iter().filter_map(|i| i.rel.parent()).collect();
    let mut bins: Vec<(u64, Vec<usize>)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let skip = match item.kind {
            Kind::Link(_) => true,
            // Folders with something in them come back by themselves.
            Kind::Dir => parents.contains(item.rel.as_path()),
            Kind::File(_) => false,
        };
        if skip {
            continue;
        }
        let mut zip = zip::ZipWriter::new_stream(Count(0));
        zip_item(&mut zip, item, progress)?;
        let size = zip.finish()?.into_inner().0;
        if size > limit {
            return Ok(None);
        }
        match bins.iter_mut().find(|(used, _)| used + size <= limit) {
            Some((used, list)) => {
                *used += size;
                list.push(i);
            }
            None => bins.push((size, vec![i])),
        }
    }
    if bins.is_empty() {
        bins.push((0, vec![]));
    }
    Ok(Some(bins.into_iter().map(|b| b.1).collect()))
}

struct Count(u64);

impl Write for Count {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Read the finished zips back and compare every file with the original.
fn verify_zips(out: &Path, items: &[Item], progress: &Progress) -> Result<()> {
    let mut left: HashMap<String, &Item> = HashMap::new();
    for item in items {
        left.insert(zip_entry_name(&item.rel)?, item);
    }
    let made: Vec<_> = fs::read_dir(out)?.map(|e| Ok(e?.path())).collect::<io::Result<_>>()?;
    let made = made.into_iter().filter(|p| lower_name(p).ends_with(".zip") || payload_name(p).is_some());
    for path in one_per_set(made.collect()) {
        let source = Source::open(&path)?;
        source.check(progress)?;
        progress.start("Checking the new copy".into(), source.len());
        let input = Tracked { inner: BufReader::new(source.reader()), progress };
        let mut zip = zip::ZipArchive::new(input)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let item = left
                .remove(entry.name()?.trim_end_matches('/'))
                .ok_or_else(|| anyhow!("unexpected extra entry"))?;
            if matches!(item.kind, Kind::File(_)) {
                same_content(&mut entry, &item.abs)?;
            }
        }
    }
    if left.values().any(|i| !matches!(i.kind, Kind::Dir)) {
        bail!("some files are missing");
    }
    Ok(())
}

// ---------------------------------------------------------------- split and join

pub fn split_file(src: &Path, size: u64, cut: Cut, delete: bool, progress: &Progress) -> Result<Done> {
    let (dir, name) = split(src)?;
    let meta = fs::symlink_metadata(src)?;
    if !meta.is_file() {
        bail!("Only a file can be split. Use Compress for folders.");
    }
    if meta.len() <= size {
        bail!("The file already fits in one piece of that size");
    }
    let shown = name.to_string_lossy();
    progress.start(format!("Splitting {shown}"), meta.len());
    let tmp = temp_dir(dir)?;
    let out = tmp.path().join("out");
    fs::create_dir(&out)?;
    let mut writer = SplitWriter::new(&out, Some(size), cut)?;
    let mut input = BufReader::with_capacity(1 << 20, ExactFile::open(src, meta.len(), progress)?);
    io::copy(&mut input, &mut writer)?;
    let first = finish(writer, cut, name, name, progress)?;
    if delete {
        let source = Source::open(&first)?;
        progress.start(format!("Checking {shown}"), source.len());
        let mut input = Tracked { inner: source.reader(), progress };
        same_content(&mut input, src).context(NOT_DELETED)?;
    }
    share_like_source(&out, &meta)?;
    let path = publish_all(&out, dir, &shown)?;
    let warning = delete
        .then(|| fs::remove_file(src).err())
        .flatten()
        .map(|e| format!("Split, but the original could not be deleted: {e}"));
    Ok(Done { path, warning })
}

pub fn join(src: &Path, progress: &Progress) -> Result<Done> {
    let (dir, _) = split(src)?;
    let source = Source::open(src)?;
    if !source.is_pieces {
        bail!("This is not a piece of a split file");
    }
    source.check(progress)?;
    progress.start(format!("Joining {}", source.name.to_string_lossy()), source.len());
    let mut tmp = temp_file(dir)?;
    let mut input = BufReader::with_capacity(1 << 20, Tracked { inner: source.reader(), progress });
    io::copy(&mut input, &mut tmp)?;
    copy_meta(&fs::metadata(src)?, tmp.as_file());
    let path = publish(tmp, dir, &source.name)?;
    let warning = (!source.count_known).then(|| {
        "Joined, but there was no checklist, so a missing last piece would not be noticed. \
         Open the result to make sure it is complete"
            .into()
    });
    Ok(Done { path, warning })
}
