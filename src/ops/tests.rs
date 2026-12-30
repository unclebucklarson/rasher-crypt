use super::*;
use std::collections::BTreeMap;

fn pw(s: &str) -> SecretString {
    SecretString::from(s.to_owned())
}

fn encrypt(src: &Path, password: &SecretString, delete: bool, p: &Progress) -> Result<Done> {
    super::encrypt(src, password, false, delete, p)
}

fn go() -> Progress {
    Progress::default()
}

fn options(name: &str, piece: Option<u64>, style: Style, password: Option<&str>, delete: bool) -> PackOptions {
    PackOptions { name: name.into(), piece, style, password: password.map(pw), delete }
}

/// Plain zip, named after the first item.
fn compress(sources: &[PathBuf], p: &Progress) -> Result<Done> {
    let name = sources[0].file_stem().unwrap().to_str().unwrap();
    pack(sources, &options(name, None, Style::Numbered, None, false), p)
}

fn bytes(len: usize) -> Vec<u8> {
    let mut x = 1u32;
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 24) as u8
        })
        .collect()
}

fn make_tree(root: &Path) {
    fs::create_dir_all(root.join("sub/empty")).unwrap();
    fs::write(root.join("a.txt"), "hello").unwrap();
    fs::write(root.join("zero"), "").unwrap();
    fs::write(root.join("sub/ünï 日本.bin"), bytes(300_000)).unwrap();
    let long = "long-name-".repeat(15);
    fs::create_dir_all(root.join(&long)).unwrap();
    fs::write(root.join(&long).join(&long), "deep").unwrap();
}

/// Relative path -> content (None for folders), for comparing trees.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    scan(root, &go())
        .unwrap()
        .into_iter()
        .map(|i| {
            let rel = i.abs.strip_prefix(root).unwrap().to_path_buf();
            let data = match i.kind {
                Kind::Dir => None,
                Kind::File(_) => Some(fs::read(&i.abs).unwrap()),
                Kind::Link(t) => Some(t.into_os_string().into_encoded_bytes()),
            };
            (rel, data)
        })
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

#[test]
fn file_round_trip_at_chunk_boundaries() {
    for len in [0, 1, 65535, 65536, 65537, 200_000] {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("report.pdf");
        fs::write(&src, bytes(len)).unwrap();
        let enc = encrypt(&src, &pw("pass"), true, &go()).unwrap();
        assert!(enc.warning.is_none());
        assert_eq!(names(t.path()), ["report.pdf.age"]);
        let dec = decrypt(&enc.path, &pw("pass"), true, &go()).unwrap();
        assert_eq!(fs::read(dec.path).unwrap(), bytes(len));
        assert_eq!(names(t.path()), ["report.pdf"]);
    }
}

#[test]
fn folder_round_trip() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("My Photos");
    make_tree(&src);
    let before = snapshot(&src);
    let enc = encrypt(&src, &pw("pass"), true, &go()).unwrap();
    assert!(enc.warning.is_none(), "{:?}", enc.warning);
    assert_eq!(names(t.path()), ["My Photos.folder.tgz.age"]);
    let dec = decrypt(&enc.path, &pw("pass"), true, &go()).unwrap();
    assert_eq!(dec.path, src);
    assert_eq!(snapshot(&src), before);
    assert_eq!(names(t.path()), ["My Photos"]);
}

#[test]
fn originals_stay_unless_asked_and_nothing_is_overwritten() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("a.txt");
    fs::write(&src, "one").unwrap();
    let e1 = encrypt(&src, &pw("p"), false, &go()).unwrap();
    let e2 = encrypt(&src, &pw("p"), false, &go()).unwrap();
    fs::write(&src, "two").unwrap();
    let d = decrypt(&e2.path, &pw("p"), false, &go()).unwrap();
    assert_eq!(e1.path.file_name().unwrap(), "a.txt.age");
    assert_eq!(e2.path.file_name().unwrap(), "a (2).txt.age");
    assert_eq!(d.path.file_name().unwrap(), "a (2).txt");
    assert_eq!(fs::read(&src).unwrap(), b"two");
    assert_eq!(fs::read(&d.path).unwrap(), b"one");
    let d = decrypt(&e1.path, &pw("p"), false, &go()).unwrap();
    assert_eq!(d.path.file_name().unwrap(), "a (3).txt");
}

#[test]
fn numbered_names_keep_their_endings() {
    let n = |s: &str| numbered(OsStr::new(s), 2, false).into_string().unwrap();
    assert_eq!(n("x.folder.tgz.age"), "x (2).folder.tgz.age");
    assert_eq!(n("My.Pics.folder.tgz.age"), "My.Pics (2).folder.tgz.age");
    assert_eq!(n("noext"), "noext (2)");
}

#[test]
fn wrong_password_leaves_everything_alone() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("a.txt");
    fs::write(&src, "one").unwrap();
    let e = encrypt(&src, &pw("right"), true, &go()).unwrap();
    let err = decrypt(&e.path, &pw("wrong"), true, &go()).unwrap_err();
    assert_eq!(err.to_string(), "Wrong password");
    assert_eq!(names(t.path()), ["a.txt.age"]);
}

#[test]
fn damage_and_truncation_are_detected() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("f");
    fs::write(&file, bytes(200_000)).unwrap();
    let dir = t.path().join("d");
    make_tree(&dir);
    for src in [&file, &dir] {
        let e = encrypt(src, &pw("p"), true, &go()).unwrap().path;
        let good = fs::read(&e).unwrap();
        let mut flipped = good.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 1;
        let mut last = good.clone();
        *last.last_mut().unwrap() ^= 1;
        for bad in [flipped, last, good[..good.len() - 1].to_vec(), good[..good.len() / 2].to_vec()] {
            fs::write(&e, bad).unwrap();
            let before = names(t.path());
            assert!(decrypt(&e, &pw("p"), true, &go()).is_err());
            assert_eq!(names(t.path()), before, "no partial output, input kept");
        }
        fs::remove_file(&e).unwrap();
    }
}

#[test]
fn verify_rejects_anything_that_differs() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    let e = encrypt(&src, &pw("p"), false, &go()).unwrap().path;
    let check = || verify(File::open(&e).unwrap(), &pw("p"), true, None, &scan(&src, &go()).unwrap(), &go());
    check().unwrap();
    fs::write(src.join("a.txt"), "hellO").unwrap();
    assert!(check().is_err());
    fs::write(src.join("a.txt"), "hello").unwrap();
    check().unwrap();
    fs::write(src.join("new"), "x").unwrap();
    assert!(check().is_err());
}

#[test]
fn delete_spares_files_added_later() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    let items = scan(&src, &go()).unwrap();
    fs::write(src.join("late"), "x").unwrap();
    assert!(delete_items(&items).unwrap().contains("could NOT be deleted"));
    assert_eq!(names(&src), ["late"]);
}

#[test]
fn cancel_leaves_no_trace() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    let p = go();
    p.cancel.store(true, Relaxed);
    assert!(encrypt(&src, &pw("p"), true, &p).is_err());
    assert!(compress(std::slice::from_ref(&src), &p).is_err());
    let zip = compress(std::slice::from_ref(&src), &go()).unwrap().path;
    assert!(extract(&zip, &p).is_err());
    assert_eq!(names(t.path()), ["d", "d.zip"]);
}

#[test]
fn a_real_tgz_comes_back_as_a_tgz() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("backup.tar.gz");
    fs::write(&src, "whatever").unwrap();
    let e = encrypt(&src, &pw("p"), true, &go()).unwrap();
    let d = decrypt(&e.path, &pw("p"), true, &go()).unwrap();
    assert_eq!(d.path, src);
    assert_eq!(fs::read(&src).unwrap(), b"whatever");
}

#[test]
fn zip_round_trip() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("Photos");
    make_tree(&src);
    let zip = compress(std::slice::from_ref(&src), &go()).unwrap().path;
    assert_eq!(zip.file_name().unwrap(), "Photos.zip");
    let out = extract(&zip, &go()).unwrap().path;
    assert_eq!(out.file_name().unwrap(), "Photos (2)");
    assert_eq!(snapshot(&out), snapshot(&src));

    let other = t.path().join("x.txt");
    fs::write(&other, "x").unwrap();
    let many = compress(&[src, other], &go()).unwrap().path;
    let out = extract(&many, &go()).unwrap().path;
    assert_eq!(names(&out), ["Photos", "x.txt"]);
}

#[test]
fn tgz_extracts() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let gz = write_tar(gz, None, &scan(&src, &go()).unwrap(), &go()).unwrap();
    let archive = t.path().join("d.tgz");
    fs::write(&archive, gz.finish().unwrap()).unwrap();
    let out = extract(&archive, &go()).unwrap().path;
    assert_eq!(snapshot(&out), snapshot(&src));
}

#[test]
fn zip_cannot_escape_its_folder() {
    let t = tempfile::tempdir().unwrap();
    let work = t.path().join("work");
    fs::create_dir(&work).unwrap();
    let path = work.join("evil.zip");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("../../../evil.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"x").unwrap();
    zip.finish().unwrap();
    assert!(extract(&path, &go()).is_err());
    assert_eq!(names(&work), ["evil.zip"]);
    assert_eq!(names(t.path()), ["work"]);
}

#[test]
fn file_that_changes_size_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let f = t.path().join("f");
    fs::write(&f, "12345").unwrap();
    for len in [4, 6] {
        let p = go();
        let mut r = ExactFile::open(&f, len, &p).unwrap();
        assert!(io::copy(&mut r, &mut io::sink()).is_err());
    }
}

#[cfg(unix)]
#[test]
fn unix_links_permissions_and_times() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let t = tempfile::tempdir().unwrap();
    let outside = t.path().join("outside");
    fs::write(&outside, "keep me").unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    symlink("../outside", src.join("link")).unwrap();
    symlink("nowhere", src.join("dangling")).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(src.join("a.txt"), fs::Permissions::from_mode(0o600)).unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    File::open(src.join("a.txt")).unwrap().set_modified(old).unwrap();

    // The selected item itself being a link is refused: only the link would vanish.
    assert!(encrypt(&src.join("link"), &pw("p"), true, &go()).is_err());

    let before = snapshot(&src);
    let e = encrypt(&src, &pw("p"), true, &go()).unwrap().path;
    assert!(!src.exists());
    assert_eq!(fs::read(&outside).unwrap(), b"keep me");
    decrypt(&e, &pw("p"), true, &go()).unwrap();
    assert_eq!(snapshot(&src), before);
    assert_eq!(mode(&src.join("a.txt")), 0o600);
    assert_eq!(fs::metadata(src.join("a.txt")).unwrap().modified().unwrap(), old);

    let secret = t.path().join("secret");
    fs::write(&secret, "x").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    File::open(&secret).unwrap().set_modified(old).unwrap();
    let e = encrypt(&secret, &pw("p"), true, &go()).unwrap().path;
    decrypt(&e, &pw("p"), true, &go()).unwrap();
    assert_eq!(mode(&secret), 0o600);
    assert_eq!(fs::metadata(&secret).unwrap().modified().unwrap(), old);
}

#[cfg(unix)]
#[test]
fn read_only_folder_can_be_restored() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("d");
    make_tree(&src);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    let e = encrypt(&src, &pw("p"), false, &go()).unwrap().path;
    let out = decrypt(&e, &pw("p"), false, &go()).unwrap().path;
    assert_eq!(snapshot(&out), snapshot(&src));
    assert_eq!(fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o555);
    for d in [src, out] {
        fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

// ---------------------------------------------------------------- pieces

fn sizes(dir: &Path, limit: u64) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        assert!(e.metadata().unwrap().len() <= limit, "{:?} is too large", e.path());
    }
}

/// Every style, with and without password, one file or many: pack, delete, restore, compare.
#[test]
fn pack_round_trips_in_every_combination() {
    for style in [Style::Separate, Style::Numbered, Style::Rasher] {
        for password in [None, Some("p")] {
            for piece in [None, Some(40_000), Some(5_000_000)] {
                for many in [false, true] {
                    let what = format!("{style:?} {password:?} {piece:?} many={many}");
                    let t = tempfile::tempdir().unwrap();
                    let src = t.path().join("Pics");
                    make_tree(&src);
                    let mut sources = vec![src.clone()];
                    if many {
                        let f = t.path().join("note.txt");
                        fs::write(&f, bytes(90_000)).unwrap();
                        sources.push(f);
                    }
                    let before = snapshot(t.path());
                    let done = pack(&sources, &options("Stuff", piece, style, password, true), &go())
                        .expect(&what);
                    assert_eq!(names(t.path()).len(), 1, "{what}: originals gone, one result");
                    let mut open = done.path.clone();
                    if open.is_dir() {
                        assert_eq!(done.path.file_name().unwrap(), "Stuff pieces");
                        sizes(&open, piece.unwrap());
                        // Any piece will do as the starting point; take the last.
                        let last = names(&open).into_iter().rfind(|n| !n.ends_with(".txt")).unwrap();
                        open = open.join(last);
                    }
                    let out = match password {
                        Some(p) => decrypt(&open, &pw(p), true, &go()).expect(&what).path,
                        None => extract(&open, &go()).expect(&what).path,
                    };
                    if password.is_some() && done.path.is_dir() {
                        assert_eq!(names(&done.path).len(), 1, "{what}: pieces and checklist deleted");
                    }
                    let after = snapshot(&out);
                    // A lone encrypted folder comes back as itself, everything else inside "Stuff".
                    let expected: BTreeMap<_, _> = if !many && password.is_some() {
                        assert_eq!(out.file_name().unwrap(), "Pics", "{what}");
                        before.iter().filter_map(|(k, v)| Some((k.strip_prefix("Pics").ok()?.into(), v.clone()))).collect()
                    } else {
                        before
                    };
                    assert_eq!(after, expected, "{what}");
                }
            }
        }
    }
}

#[test]
fn separate_zips_open_alone_and_respect_the_limit() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("Pics");
    fs::create_dir_all(src.join("empty")).unwrap();
    for i in 0..10 {
        fs::write(src.join(format!("{i}.jpg")), &bytes(40_000 + i)[i..]).unwrap();
    }
    let o = options("Pics", Some(100_000), Style::Separate, None, true);
    let done = pack(&[src], &o, &go()).unwrap();
    assert!(done.warning.is_none());
    sizes(&done.path, 100_000);
    let zips = names(&done.path);
    assert_eq!(zips.len(), 5, "two per zip: {zips:?}");
    let mut total = 0;
    for z in zips {
        let out = extract(&done.path.join(z), &go()).unwrap().path;
        total += snapshot(&out).values().flatten().count();
    }
    assert_eq!(total, 10);
}

#[test]
fn a_too_large_file_falls_back_to_numbered_pieces() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("big.bin");
    fs::write(&src, bytes(50_000)).unwrap();
    let done = pack(&[src], &options("big", Some(20_000), Style::Separate, None, false), &go()).unwrap();
    assert!(done.warning.unwrap().contains("numbered pieces"));
    assert_eq!(
        names(&done.path),
        ["big.zip.001", "big.zip.002", "big.zip.003", "big.zip.checklist.txt"]
    );
}

#[test]
fn split_and_join() {
    for cut in [Cut::Numbered, Cut::Rasher] {
        for len in [2001, 4000, 4001, 25_000] {
            let t = tempfile::tempdir().unwrap();
            let src = t.path().join("film.mp4");
            fs::write(&src, bytes(len)).unwrap();
            let done = split_file(&src, 2000, cut, true, &go()).unwrap();
            assert!(!src.exists());
            sizes(&done.path, 2000);
            let piece = names(&done.path).into_iter().find(|n| !n.ends_with(".txt")).unwrap();
            let joined = join(&done.path.join(piece), &go()).unwrap();
            assert!(joined.warning.is_none());
            assert_eq!(joined.path.file_name().unwrap(), "film.mp4");
            assert_eq!(fs::read(joined.path).unwrap(), bytes(len));
        }
    }
}

#[test]
fn missing_damaged_and_swapped_pieces_are_named() {
    for cut in [Cut::Numbered, Cut::Rasher] {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("film.mp4");
        fs::write(&src, bytes(9000)).unwrap();
        let dir = split_file(&src, 2000, cut, false, &go()).unwrap().path;
        let p: Vec<_> = names(&dir).into_iter().filter(|n| !n.ends_with(".txt")).map(|n| dir.join(n)).collect();
        let err = |from: &Path| format!("{:#}", join(from, &go()).unwrap_err());

        for gone in [0, 2, p.len() - 1] {
            let data = fs::read(&p[gone]).unwrap();
            fs::remove_file(&p[gone]).unwrap();
            let from = &p[if gone == 0 { 1 } else { 0 }];
            assert_eq!(err(from), format!("Piece {} of {} is missing", gone + 1, p.len()));
            fs::write(&p[gone], data).unwrap();
        }
        let good = fs::read(&p[2]).unwrap();
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&p[2], bad).unwrap();
        assert!(err(&p[0]).contains("Damaged piece(s): 3 of"), "{}", err(&p[0]));
        fs::write(&p[2], &good[..good.len() - 1]).unwrap();
        assert!(err(&p[0]).to_lowercase().contains("damaged"));
        fs::write(&p[2], good).unwrap();

        // Names swapped: numbered pieces must notice, Rasher pieces must not care.
        let tmp = dir.join("x");
        fs::rename(&p[0], &tmp).unwrap();
        fs::rename(&p[1], &p[0]).unwrap();
        fs::rename(&tmp, &p[1]).unwrap();
        match cut {
            Cut::Numbered => assert!(err(&p[0]).contains("1, 2 of")),
            Cut::Rasher => {
                fs::rename(&p[3], dir.join("holiday.rasher")).unwrap();
                let out = join(&p[0], &go()).unwrap().path;
                assert_eq!(fs::read(out).unwrap(), bytes(9000));
            }
        }
        assert!(names(&dir).iter().all(|n| !n.starts_with(".rasher-")), "no leftovers");
    }
}

#[test]
fn pieces_without_a_checklist_join_with_a_warning() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("f.bin");
    fs::write(&src, bytes(5000)).unwrap();
    let dir = split_file(&src, 2000, Cut::Numbered, false, &go()).unwrap().path;
    fs::remove_file(dir.join("f.bin.checklist.txt")).unwrap();
    let done = join(&dir.join("f.bin.002"), &go()).unwrap();
    assert!(done.warning.unwrap().contains("no checklist"));
    assert_eq!(fs::read(done.path).unwrap(), bytes(5000));
}

#[test]
fn ordinary_files_are_not_mistaken_for_pieces() {
    let t = tempfile::tempdir().unwrap();
    for n in ["log.123", "fake.rasher", "a.txt"] {
        fs::write(t.path().join(n), "x").unwrap();
        assert!(payload_name(&t.path().join(n)).is_none(), "{n}");
        assert!(join(&t.path().join(n), &go()).is_err());
    }
}

#[test]
fn unsafe_names_are_refused() {
    for bad in ["", " ", "a/b", "..", "a\\b", "C:x", "x.", "x ", "a\nb"] {
        assert!(check_name(bad).is_err(), "{bad:?}");
    }
    check_name("My Photos 2026.zip").unwrap();
}

#[test]
fn too_many_pieces_is_an_error_and_leaves_nothing() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("f.bin");
    File::create(&src).unwrap().set_len(1024 * 10_050).unwrap();
    let e = split_file(&src, 1024, Cut::Numbered, true, &go()).unwrap_err();
    assert!(e.to_string().contains("larger size"));
    assert_eq!(names(t.path()), ["f.bin"]);
}

// ---------------------------------------------------------------- hidden names and Peek

#[test]
fn hidden_names_come_back() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("Divorce lawyer.txt");
    let dir = t.path().join("Medical");
    fs::write(&file, "secret").unwrap();
    make_tree(&dir);
    let before = snapshot(t.path());
    for p in [&file, &dir] {
        super::encrypt(p, &pw("p"), true, true, &go()).unwrap();
    }
    let hidden = names(t.path());
    assert_eq!(hidden, ["Locked (2).folder.tgz.age", "Locked.folder.tgz.age"]);
    for n in hidden {
        decrypt(&t.path().join(n), &pw("p"), true, &go()).unwrap();
    }
    assert_eq!(snapshot(t.path()), before);
}

/// Peek at a file, a hidden file and a folder: look, change, save, and leave nothing.
#[test]
fn peek_shows_saves_and_cleans_up() {
    for (hide, folder) in [(false, false), (true, false), (false, true)] {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("thing");
        let inner = |top: &Path| if folder { top.join("a.txt") } else { top.to_path_buf() };
        if folder {
            make_tree(&src);
        } else {
            fs::write(&src, "hello").unwrap();
        }
        let e = super::encrypt(&src, &pw("p"), hide, true, &go()).unwrap().path;
        let listing = names(t.path());

        let v = View::open(&e, &pw("p"), &go()).unwrap();
        let top = v.top.clone();
        assert_eq!(v.name(), "thing");
        assert_eq!(fs::read(inner(&top)).unwrap(), b"hello");
        assert_eq!(names(t.path()), listing, "nothing readable appears next to the file");
        fs::write(top.with_file_name("Thumbs.db"), "junk").unwrap();
        assert!(!v.changed(&go()).unwrap());
        v.close().ok().unwrap();
        assert!(!top.exists());

        let mut v = View::open(&e, &pw("p"), &go()).unwrap();
        fs::write(inner(&v.top), "changed").unwrap();
        assert!(v.changed(&go()).unwrap());
        v.save(&go()).unwrap();
        assert!(!v.changed(&go()).unwrap());
        let top = v.top.clone();
        drop(v);
        assert!(!top.exists());
        assert_eq!(names(t.path()), listing);
        let d = decrypt(&e, &pw("p"), true, &go()).unwrap().path;
        assert_eq!(fs::read(inner(&d)).unwrap(), b"changed");
    }
}

#[test]
fn peek_never_loses_changes_it_cannot_save() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("a.txt");
    fs::write(&src, "one").unwrap();
    let e = encrypt(&src, &pw("p"), true, &go()).unwrap().path;
    let before = fs::read(&e).unwrap();
    let mut v = View::open(&e, &pw("p"), &go()).unwrap();
    fs::write(v.top.with_file_name("saved as.txt"), "new").unwrap();
    assert!(v.changed(&go()).unwrap());
    assert!(v.save(&go()).is_err());
    assert!(v.top.exists());
    assert_eq!(fs::read(&e).unwrap(), before);
    assert!(View::open(&e, &pw("wrong"), &go()).is_err());
}
