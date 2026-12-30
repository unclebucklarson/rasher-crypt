use super::*;
use egui_kittest::{Harness, kittest::Queryable};
use std::fs;

struct Lazy(Option<App>, PathBuf);

fn harness(dir: &Path) -> Harness<'static, Lazy> {
    let mut h = Harness::builder().with_size([900.0, 600.0]).with_max_steps(20).with_step_dt(1.0 / 60.0).build_ui_state(
        |ui, s: &mut Lazy| {
            let app = s.0.get_or_insert_with(|| App::new(ui.ctx(), s.1.clone()));
            app.show(ui);
        },
        Lazy(None, dir.to_path_buf()),
    );
    h.run_steps(3);
    h
}

fn app<'a>(h: &'a Harness<'static, Lazy>) -> &'a App {
    h.state().0.as_ref().unwrap()
}

fn click(h: &mut Harness<'static, Lazy>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn finish(h: &mut Harness<'static, Lazy>) {
    for _ in 0..500 {
        h.step();
        if app(h).job.is_none() {
            h.run_steps(3);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("job did not finish");
}

fn type_into(h: &mut Harness<'static, Lazy>, label: &str, text: &str) {
    h.get_by_label(label).focus();
    h.run_steps(2);
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

fn listed(h: &Harness<'static, Lazy>) -> Vec<String> {
    app(h).entries.iter().map(|e| e.name.clone()).collect()
}

fn dialog_text(h: &Harness<'static, Lazy>) -> String {
    match &app(h).dialog {
        Some(Dialog::Message { text, .. }) => text.clone(),
        Some(Dialog::Confirm { shown, .. }) => format!("confirm, shown={shown}"),
        Some(Dialog::File(_)) => "file dialog".into(),
        Some(Dialog::Pack(_)) => "pack dialog".into(),
        Some(Dialog::Password(d)) => format!("password dialog: {}", d.error),
        None => String::new(),
    }
}

#[test]
fn encrypt_and_decrypt_by_clicking() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("notes.txt"), "secret").unwrap();
    let mut h = harness(t.path());

    // Nothing selected: the button does nothing.
    click(&mut h, "Encrypt");
    assert!(app(&h).dialog.is_none());

    click(&mut h, "notes.txt");
    assert_eq!(app(&h).selected.len(), 1);
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "correct horse");
    type_into(&mut h, "Type it again:", "correct hors");
    click(&mut h, "OK");
    assert!(dialog_text(&h).contains("not the same"));
    assert!(app(&h).job.is_none());
    type_into(&mut h, "Type it again:", "e");
    click(&mut h, "Delete the original after checking the encrypted copy");
    click(&mut h, "OK");
    click(&mut h, "Skip");
    finish(&mut h);
    assert_eq!(dialog_text(&h), "");
    assert_eq!(listed(&h), ["notes.txt.age"]);

    // The result is left selected, so it can be decrypted straight away.
    click(&mut h, "Decrypt");
    type_into(&mut h, "Password:", "wrong");
    click(&mut h, "OK");
    finish(&mut h);
    assert!(dialog_text(&h).contains("Wrong password"));
    click(&mut h, "Cancel");
    assert_eq!(listed(&h), ["notes.txt.age"]);

    click(&mut h, "notes.txt.age");
    click(&mut h, "Decrypt");
    type_into(&mut h, "Password:", "correct horse");
    h.key_press(Key::Enter);
    h.run_steps(3);
    finish(&mut h);
    assert_eq!(listed(&h), ["notes.txt", "notes.txt.age"]);
    assert_eq!(fs::read(t.path().join("notes.txt")).unwrap(), b"secret");
}

#[test]
fn keeping_the_original_shows_a_reminder() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "a.txt");
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "p");
    type_into(&mut h, "Type it again:", "p");
    click(&mut h, "OK");
    finish(&mut h);
    assert!(dialog_text(&h).contains("anyone can read them"));
    assert_eq!(listed(&h), ["a.txt", "a.txt.age"]);
}

#[test]
fn enter_means_ok_even_on_a_checkbox() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "a.txt");
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "p");
    type_into(&mut h, "Type it again:", "p");
    for key in [Key::Tab, Key::Tab, Key::Tab, Key::Space, Key::Enter, Key::Enter, Key::Enter] {
        h.key_press(key);
        h.run_steps(3);
    }
    finish(&mut h);
    assert_eq!(listed(&h), ["a.txt.age"], "the delete box stayed ticked");

    // On Cancel, Enter cancels.
    click(&mut h, "Decrypt");
    h.get_by_label("Cancel").focus();
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(app(&h).dialog.is_none() && app(&h).job.is_none());
}

#[test]
fn compress_and_extract_by_clicking() {
    let t = tempfile::tempdir().unwrap();
    fs::create_dir(t.path().join("Pics")).unwrap();
    fs::write(t.path().join("Pics/1.jpg"), "img").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "Pics");
    click(&mut h, "Compress");
    click(&mut h, "OK");
    finish(&mut h);
    assert_eq!(listed(&h), ["Pics", "Pics.zip"]);
    click(&mut h, "Extract");
    finish(&mut h);
    assert_eq!(listed(&h), ["Pics", "Pics (2)", "Pics.zip"]);
    assert_eq!(fs::read(t.path().join("Pics (2)/1.jpg")).unwrap(), b"img");
}

#[test]
fn navigation_and_keyboard() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path().to_path_buf();
    fs::create_dir_all(root.join("one/two")).unwrap();
    for n in ["a", "b", "c"] {
        fs::write(root.join(n), n).unwrap();
    }
    let mut h = harness(&root);
    assert_eq!(listed(&h), ["one", "a", "b", "c"]);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(app(&h).dir, root.join("one"));
    h.key_press(Key::Backspace);
    h.run_steps(3);
    assert_eq!(app(&h).dir, root);
    assert_eq!(app(&h).selection(), [root.join("one")]);
    click(&mut h, "Back");
    assert_eq!(app(&h).dir, root.join("one"));
    click(&mut h, "Forward");
    assert_eq!(app(&h).dir, root);

    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(app(&h).selected.len(), 2, "selection starts at the first row after Forward");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    assert_eq!(app(&h).selected.len(), 4);
    click(&mut h, "b");
    h.get_by_label("a").click_modifiers(Modifiers::COMMAND);
    h.run_steps(3);
    assert_eq!(app(&h).selected.len(), 2);

    // Files that disappear must drop out of the selection.
    fs::remove_file(root.join("a")).unwrap();
    click(&mut h, "Refresh");
    assert_eq!(app(&h).selection(), [root.join("b")]);
}

#[test]
fn double_click_opens_a_folder() {
    let t = tempfile::tempdir().unwrap();
    fs::create_dir(t.path().join("sub")).unwrap();
    let mut h = harness(t.path());
    let node = h.get_by_label("sub");
    node.click();
    node.click();
    h.run_steps(4);
    assert_eq!(app(&h).dir, t.path().join("sub"));
}

#[test]
fn sizes_are_grouped() {
    assert_eq!(format_size(0), "0 KB");
    assert_eq!(format_size(1), "1 KB");
    assert_eq!(format_size(1_234_567_890), "1,205,633 KB");
}

#[test]
fn split_then_open_by_double_click() {
    let t = tempfile::tempdir().unwrap();
    let data: Vec<u8> = (0..450_000u32).map(|i| (i % 251) as u8).collect();
    fs::write(t.path().join("film.mp4"), &data).unwrap();
    let mut h = harness(t.path());
    click(&mut h, "film.mp4");
    assert!(!app(&h).can(Action::Join));
    click(&mut h, "Split");
    if let Some(Dialog::Pack(d)) = &mut h.state_mut().0.as_mut().unwrap().dialog {
        d.choose_other("0.2");
    }
    h.run_steps(3);
    h.get_by_label("This makes 3 piece(s).");
    click(&mut h, "OK");
    finish(&mut h);
    assert_eq!(listed(&h), ["film.mp4 pieces", "film.mp4"]);
    fs::remove_file(t.path().join("film.mp4")).unwrap();

    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(listed(&h).len(), 4);
    // Selecting every piece must join once, not three times.
    for n in ["film.mp4.001", "film.mp4.002", "film.mp4.003"] {
        h.get_by_label(n).click_modifiers(Modifiers::COMMAND);
        h.run_steps(3);
    }
    click(&mut h, "Join");
    finish(&mut h);
    assert_eq!(listed(&h).len(), 5);
    assert_eq!(fs::read(t.path().join("film.mp4 pieces/film.mp4")).unwrap(), data);
}

#[test]
fn compress_with_password_and_open_again() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    fs::write(t.path().join("b.txt"), "y").unwrap();
    let mut h = harness(t.path());
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    click(&mut h, "Compress");
    click(&mut h, "Rasher Crypt format: needs Rasher Crypt to open");
    click(&mut h, "Protect with a password");
    click(&mut h, "OK");
    h.get_by_label("Please type a password.");
    type_into(&mut h, "Password:", "p");
    type_into(&mut h, "Type it again:", "p");
    click(&mut h, "Delete the original after checking the new copy");
    click(&mut h, "OK");
    click(&mut h, "Skip");
    finish(&mut h);
    assert_eq!(dialog_text(&h), "");
    assert_eq!(listed(&h), ["Archive.rasher"]);
    click(&mut h, "Decrypt");
    type_into(&mut h, "Password:", "p");
    click(&mut h, "OK");
    finish(&mut h);
    assert_eq!(listed(&h), ["Archive", "Archive.rasher"]);
    assert_eq!(fs::read(t.path().join("Archive/b.txt")).unwrap(), b"y");
}

#[test]
fn tab_and_space_cannot_close_a_dialog() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "a.txt");
    click(&mut h, "Compress");
    click(&mut h, "Protect with a password");
    // The cursor is already in the password box.
    h.event(Event::Text("p".into()));
    h.run_steps(2);
    match &app(&h).dialog {
        Some(Dialog::Pack(d)) => assert_eq!(d.typed(), "p"),
        _ => panic!("dialog closed"),
    }
    for _ in 0..20 {
        h.key_press(Key::Tab);
        h.run_steps(2);
        let on_button = ["OK", "Cancel"].iter().any(|b| h.get_by_label(b).is_focused());
        if !on_button {
            h.key_press(Key::Space);
            h.run_steps(2);
        }
        assert!(app(&h).dialog.is_some());
        h.key_press(Key::Escape); // closes a list that Space may have opened
        h.run_steps(2);
        if app(&h).dialog.is_none() {
            click(&mut h, "Compress");
        }
    }
}

#[test]
fn peek_edit_save_and_lock() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("diary.txt"), "one").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "diary.txt");
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "p");
    type_into(&mut h, "Type it again:", "p");
    click(&mut h, "Hide the name (the file will be called \"Locked\")");
    click(&mut h, "Delete the original after checking the encrypted copy");
    click(&mut h, "OK");
    click(&mut h, "Skip");
    finish(&mut h);
    assert_eq!(listed(&h), ["Locked.folder.tgz.age"]);

    for (edit, expect) in [(None, "one"), (Some("two"), "one"), (None, "two")] {
        // Enter, like a double click, peeks rather than decrypts.
        h.key_press(Key::Enter);
        h.run_steps(3);
        type_into(&mut h, "Password:", "p");
        click(&mut h, "OK");
        finish(&mut h);
        let top = app(&h).peek.as_ref().unwrap().view.top.clone();
        assert_eq!(fs::read_to_string(&top).unwrap(), expect);
        assert_eq!(listed(&h), ["Locked.folder.tgz.age"]);
        if let Some(text) = edit {
            fs::write(&top, text).unwrap();
        }
        click(&mut h, "Lock");
        finish(&mut h);
        if edit.is_some() {
            assert!(top.exists(), "changes are never thrown away unasked");
            click(&mut h, "Save");
            finish(&mut h);
        }
        assert!(app(&h).peek.is_none());
        assert!(!top.exists());
    }
}

#[test]
fn new_folder_rename_and_delete() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let mut h = harness(t.path());
    h.key_press_modifiers(Modifiers::COMMAND, Key::N);
    h.run_steps(4);
    click(&mut h, "OK");
    assert_eq!(listed(&h), ["New Folder", "a.txt"]);

    let rename_to = |h: &mut Harness<'static, Lazy>, name: &str| {
        h.key_press(Key::F2);
        h.run_steps(4);
        if let Some(Dialog::File(FileDialog::Name { text, .. })) = &mut h.state_mut().0.as_mut().unwrap().dialog {
            *text = name.into();
        }
        h.run_steps(2);
        h.key_press(Key::Enter);
        h.run_steps(3);
    };
    rename_to(&mut h, "Papers");
    assert_eq!(listed(&h), ["Papers", "a.txt"]);
    rename_to(&mut h, "a.txt");
    h.get_by_label("Something with that name already exists here.");
    click(&mut h, "Cancel");
    assert_eq!(fs::read(t.path().join("a.txt")).unwrap(), b"x");

    // The folder is still selected.
    h.key_press(Key::Delete);
    h.run_steps(3);
    click(&mut h, "Cancel");
    assert_eq!(listed(&h).len(), 2);
    h.key_press(Key::Delete);
    h.run_steps(3);
    click(&mut h, "Delete for good, not to the trash");
    click(&mut h, "OK");
    finish(&mut h);
    assert_eq!(listed(&h), ["a.txt"]);
}

/// Type a password with the same slip twice, get shown it, and rescue it later.
#[test]
fn a_repeated_slip_can_be_caught_or_rescued() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "secret").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "a.txt");
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "nkyw eucwe"); // "blue river", left and right hands off
    type_into(&mut h, "Type it again:", "nkyw eucwe");
    click(&mut h, "Delete the original after checking the encrypted copy");
    click(&mut h, "OK");
    assert_eq!(dialog_text(&h), "confirm, shown=false");
    assert!(h.query_by_label("nkyw eucwe").is_none());
    click(&mut h, "Show it");
    h.get_by_label("nkyw eucwe");
    click(&mut h, "Go back");
    assert!(dialog_text(&h).starts_with("password dialog"));

    // Suppose they did not notice. Use a slip that both hands make.
    if let Some(Dialog::Password(d)) = &mut h.state_mut().0.as_mut().unwrap().dialog {
        *d.password = "BLUE RIVER".into();
        *d.again = "BLUE RIVER".into();
    }
    h.run_steps(2);
    click(&mut h, "OK");
    click(&mut h, "Show it");
    click(&mut h, "Yes, that is right");
    finish(&mut h);
    assert_eq!(listed(&h), ["a.txt.age"]);

    click(&mut h, "Decrypt");
    type_into(&mut h, "Password:", "blue river");
    click(&mut h, "OK");
    finish(&mut h);
    assert!(dialog_text(&h).contains("Wrong password"));
    click(&mut h, "Try common typing slips");
    finish(&mut h);
    match &app(&h).dialog {
        Some(Dialog::Password(d)) => assert!(d.note.contains("Caps Lock was on"), "{} {}", d.note, d.error),
        _ => panic!("no password dialog"),
    }
    click(&mut h, "OK");
    finish(&mut h);
    assert_eq!(fs::read(t.path().join("a.txt")).unwrap(), b"secret");
}

#[test]
fn caps_lock_is_noticed() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("a.txt"), "x").unwrap();
    let mut h = harness(t.path());
    click(&mut h, "a.txt");
    click(&mut h, "Encrypt");
    type_into(&mut h, "Password:", "A");
    h.get_by_label("Caps Lock seems to be on.");
    type_into(&mut h, "Password:", "a");
    assert!(h.query_by_label("Caps Lock seems to be on.").is_none());

    // It is not carried over to the next window.
    type_into(&mut h, "Password:", "A");
    click(&mut h, "Cancel");
    click(&mut h, "Encrypt");
    assert!(h.query_by_label("Caps Lock seems to be on.").is_none());
}
