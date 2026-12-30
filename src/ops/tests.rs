use super::*;
use std::collections::BTreeMap;

fn pw(s: &str) -> SecretString {
    SecretString::from(s.to_owned())
}

fn go() -> Progress {
    Progress::default()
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
    let check = || verify(&e, &pw("p"), &scan(&src, &go()).unwrap(), &go());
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
    let gz = write_tar(gz, &scan(&src, &go()).unwrap(), &go()).unwrap();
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
