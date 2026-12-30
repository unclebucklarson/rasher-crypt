//! The file manager window.

use crate::ops::{self, Done, Progress};
use crate::theme::{self, Icon, Icons};
use age::secrecy::SecretString;
use chrono::{DateTime, Local};
use eframe::egui::{self, *};
use egui_extras::{Column, TableBuilder};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering::Relaxed, mpsc};
use std::time::SystemTime;
use zeroize::Zeroizing;

mod files;
mod pack_dialog;
use files::{FileDialog, Peek, launch};
use pack_dialog::PackDialog;

struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    size: u64,
    kind: String,
    modified: Option<SystemTime>,
    icon: Icon,
    /// For a piece of a split file: the name of the whole.
    piece_of: Option<PathBuf>,
}

impl Entry {
    /// What this is once any pieces are joined.
    fn whole(&self) -> &Path {
        self.piece_of.as_deref().unwrap_or(&self.path)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Name,
    Size,
    Kind,
    Modified,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Encrypt,
    Decrypt,
    Peek,
}

impl Mode {
    fn title(self) -> &'static str {
        match self {
            Mode::Encrypt => "Encrypt",
            Mode::Decrypt => "Decrypt",
            Mode::Peek => "Peek",
        }
    }
}

struct PasswordDialog {
    mode: Mode,
    paths: Vec<PathBuf>,
    password: Zeroizing<String>,
    again: Zeroizing<String>,
    show: bool,
    hide_name: bool,
    delete: bool,
    error: String,
    /// Good news, such as a password that was found.
    note: String,
    /// The password was wrong, so offer to look for typing slips.
    offer_slips: bool,
    try_slips: bool,
    fresh: bool,
    cancel_focused: bool,
}

impl PasswordDialog {
    /// The new password, if the user should be shown it before the originals go.
    fn unseen_password(&self) -> Option<&str> {
        (self.mode == Mode::Encrypt && self.delete && !self.show).then_some(self.password.as_str())
    }
}

enum Dialog {
    Password(PasswordDialog),
    Pack(PackDialog),
    File(FileDialog),
    /// Look at the password once before the originals are deleted.
    Confirm { then: Box<Dialog>, shown: bool },
    Message { title: &'static str, text: String, warn: bool },
}

struct Outcome {
    source: PathBuf,
    result: anyhow::Result<Done>,
}

/// What a background job hands back.
enum Finished {
    Items(Vec<Outcome>),
    Opened(anyhow::Result<Box<ops::View>>),
    Checked(Box<ops::View>, anyhow::Result<bool>),
    Saved(Box<ops::View>, anyhow::Result<()>),
    Slips(anyhow::Result<Option<(Zeroizing<String>, String)>>),
}

struct Job {
    title: &'static str,
    /// Remind the user that the readable originals still exist.
    originals_kept: bool,
    /// Shown again if the password turns out to be wrong.
    retry: Option<PasswordDialog>,
    progress: Arc<Progress>,
    results: mpsc::Receiver<Finished>,
}

#[derive(Clone, Copy)]
enum Action {
    Back,
    Forward,
    Up,
    Refresh,
    SelectAll,
    Open,
    Encrypt,
    Decrypt,
    Peek,
    NewFolder,
    Rename,
    Delete,
    Compress,
    Extract,
    Split,
    Join,
    ToggleHidden,
    About,
    Exit,
}

pub struct App {
    icons: Icons,
    dir: PathBuf,
    address: String,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    entries: Vec<Entry>,
    selected: HashSet<PathBuf>,
    /// Keyboard position, and the fixed end of a Shift selection.
    cursor: usize,
    anchor: usize,
    scroll_to: Option<usize>,
    sort: (SortBy, bool),
    show_hidden: bool,
    places: Vec<(String, PathBuf, Icon)>,
    expanded: HashSet<PathBuf>,
    tree: HashMap<PathBuf, Vec<PathBuf>>,
    status: String,
    dialog: Option<Dialog>,
    job: Option<Job>,
    peek: Option<Peek>,
    quitting: bool,
    was_focused: bool,
}

const ADDRESS_ID: &str = "address";

fn password_ids() -> [Id; 2] {
    [Id::unique("password"), Id::unique("password again")]
}

impl App {
    pub fn new(ctx: &Context, dir: PathBuf) -> Self {
        theme::apply(ctx);
        let mut app = Self {
            icons: Icons::new(ctx),
            dir: PathBuf::new(),
            address: String::new(),
            back: vec![],
            forward: vec![],
            entries: vec![],
            selected: HashSet::new(),
            cursor: 0,
            anchor: 0,
            scroll_to: None,
            sort: (SortBy::Name, true),
            show_hidden: false,
            places: places(),
            expanded: HashSet::new(),
            tree: HashMap::new(),
            status: String::new(),
            dialog: None,
            job: None,
            peek: None,
            quitting: false,
            was_focused: true,
        };
        if !app.load(dir) {
            app.load(root_dir());
        }
        app.find_leftovers();
        app
    }

    // ------------------------------------------------------------ navigation

    /// Show a folder. On failure, stay put and say why.
    fn load(&mut self, dir: PathBuf) -> bool {
        let list = match std::fs::read_dir(&dir) {
            Ok(list) => list,
            Err(e) => {
                self.message("Cannot open folder", format!("{}\n\n{e}", dir.display()), true);
                self.address = self.dir.display().to_string();
                return false;
            }
        };
        self.entries = list
            .flatten()
            .filter(|e| self.show_hidden || !is_hidden(e))
            .map(|e| entry(e.path()))
            .collect();
        self.address = dir.display().to_string();
        if dir != self.dir {
            self.selected.clear();
            (self.cursor, self.anchor) = (0, 0);
            self.scroll_to = Some(0);
            self.status.clear();
        }
        self.dir = dir;
        self.resort();
        true
    }

    fn resort(&mut self) {
        let (by, ascending) = self.sort;
        self.entries.sort_by_cached_key(|e| e.name.to_lowercase());
        self.entries.sort_by(|a, b| {
            let order = match by {
                SortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Kind => a.kind.cmp(&b.kind),
                SortBy::Modified => a.modified.cmp(&b.modified),
            };
            let order = if ascending { order } else { order.reverse() };
            b.is_dir.cmp(&a.is_dir).then(order)
        });
        // Never act on something the user can no longer see.
        let present: HashSet<_> = self.entries.iter().map(|e| &e.path).collect();
        self.selected.retain(|p| present.contains(p));
        let last = self.entries.len().saturating_sub(1);
        self.cursor = self.cursor.min(last);
        self.anchor = self.anchor.min(last);
    }

    fn refresh(&mut self) {
        self.tree.clear();
        self.places = places();
        let mut dir = self.dir.clone();
        while !dir.is_dir() && dir.pop() {}
        self.load(dir);
    }

    fn go(&mut self, dir: PathBuf) {
        let old = self.dir.clone();
        if dir != old && self.load(dir) {
            self.back.push(old);
            self.forward.clear();
        }
    }

    fn history(&mut self, backwards: bool) {
        let from = if backwards { &mut self.back } else { &mut self.forward };
        let Some(dir) = from.pop() else { return };
        let old = self.dir.clone();
        if self.load(dir) {
            if backwards { &mut self.forward } else { &mut self.back }.push(old);
        }
    }

    fn go_up(&mut self) {
        let child = self.dir.clone();
        if let Some(parent) = child.parent() {
            self.go(parent.to_path_buf());
            self.select_paths([child]);
        }
    }

    fn select_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let wanted: HashSet<_> = paths.into_iter().collect();
        if let Some(i) = self.entries.iter().position(|e| wanted.contains(&e.path)) {
            (self.cursor, self.anchor, self.scroll_to) = (i, i, Some(i));
        }
        self.selected =
            self.entries.iter().filter(|e| wanted.contains(&e.path)).map(|e| e.path.clone()).collect();
    }

    /// Selected items in the order shown.
    fn selection(&self) -> Vec<PathBuf> {
        self.entries.iter().filter(|e| self.selected.contains(&e.path)).map(|e| e.path.clone()).collect()
    }

    fn click(&mut self, i: usize, modifiers: Modifiers) {
        let path = self.entries[i].path.clone();
        if modifiers.shift {
            let (a, b) = (self.anchor.min(i), self.anchor.max(i));
            self.selected = self.entries[a..=b].iter().map(|e| e.path.clone()).collect();
        } else {
            self.anchor = i;
            if !modifiers.command {
                self.selected.clear();
            }
            if !self.selected.remove(&path) {
                self.selected.insert(path);
            }
        }
        self.cursor = i;
    }

    fn can(&self, action: Action) -> bool {
        let mut chosen = self.entries.iter().filter(|e| self.selected.contains(&e.path)).peekable();
        let any = chosen.peek().is_some();
        let mut all = |test: fn(&Entry) -> bool| any && chosen.all(|e| !e.is_dir && test(e));
        match action {
            Action::Back => !self.back.is_empty(),
            Action::Forward => !self.forward.is_empty(),
            Action::Up => self.dir.parent().is_some(),
            Action::Open | Action::Rename => self.selected.len() == 1,
            Action::Delete => any,
            Action::Peek => {
                all(|e| ops::is_encrypted(e.whole())) && ops::one_per_set(self.selection()).len() == 1
            }
            Action::Encrypt => any && !chosen.any(|e| ops::is_encrypted(&e.path)),
            Action::Decrypt => all(|e| ops::is_encrypted(e.whole())),
            Action::Compress => any,
            Action::Extract => all(|e| ops::is_archive(e.whole())),
            Action::Split => self.selected.len() == 1 && all(|e| e.piece_of.is_none() && e.size > 0),
            Action::Join => all(|e| e.piece_of.is_some()),
            _ => true,
        }
    }

    fn run(&mut self, action: Action, ctx: &Context) {
        if !self.can(action) {
            return;
        }
        match action {
            Action::Back => self.history(true),
            Action::Forward => self.history(false),
            Action::Up => self.go_up(),
            Action::Refresh => self.refresh(),
            Action::SelectAll => self.selected = self.entries.iter().map(|e| e.path.clone()).collect(),
            Action::Open => self.open(ctx),
            Action::Encrypt => self.ask_password(Mode::Encrypt),
            Action::Decrypt => self.ask_password(Mode::Decrypt),
            Action::Peek => self.ask_password(Mode::Peek),
            Action::NewFolder => self.ask_new_folder(),
            Action::Rename => self.ask_rename(),
            Action::Delete => self.ask_delete(),
            Action::Compress | Action::Split => {
                let split = matches!(action, Action::Split);
                self.dialog = Some(Dialog::Pack(PackDialog::new(ctx, self.selection(), split)));
            }
            Action::Extract => {
                let paths = ops::one_per_set(self.selection());
                self.start(ctx, "Extract", false, move |progress| each(paths, progress, ops::extract));
            }
            Action::Join => {
                let paths = ops::one_per_set(self.selection());
                self.start(ctx, "Join", false, move |progress| each(paths, progress, ops::join));
            }
            Action::ToggleHidden => {
                self.show_hidden = !self.show_hidden;
                self.refresh();
            }
            Action::About => self.message(
                "About Rasher Crypt",
                format!(
                    "Rasher Crypt {}\n\nFiles are encrypted with your password in the open \"age\" \
                     format (age-encryption.org), so the official age program can open them too.\n\n\
                     There is no way to recover a forgotten password.",
                    env!("CARGO_PKG_VERSION")
                ),
                false,
            ),
            Action::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn open(&mut self, ctx: &Context) {
        let Some(path) = self.selection().pop() else { return };
        if path.is_dir() {
            self.go(path);
        } else if self.can(Action::Peek) {
            self.ask_password(Mode::Peek);
        } else if self.can(Action::Join) {
            let next = if self.can(Action::Extract) { Action::Extract } else { Action::Join };
            self.run(next, ctx);
        } else if let Err(e) = launch(&path) {
            self.message("Cannot open file", e.to_string(), true);
        }
    }

    // ------------------------------------------------------------ jobs

    fn message(&mut self, title: &'static str, text: String, warn: bool) {
        self.dialog = Some(Dialog::Message { title, text, warn });
    }

    fn ask_password(&mut self, mode: Mode) {
        self.dialog = Some(Dialog::Password(PasswordDialog {
            mode,
            paths: ops::one_per_set(self.selection()),
            // Room to type without the text being moved, which would leave copies behind.
            password: Zeroizing::new(String::with_capacity(256)),
            again: Zeroizing::new(String::with_capacity(256)),
            show: false,
            hide_name: false,
            delete: false,
            error: String::new(),
            note: String::new(),
            offer_slips: false,
            try_slips: false,
            fresh: true,
            cancel_focused: false,
        }));
    }

    fn start(
        &mut self,
        ctx: &Context,
        title: &'static str,
        originals_kept: bool,
        work: impl FnOnce(&Progress) -> Vec<Outcome> + Send + 'static,
    ) {
        self.start_job(ctx, title, |progress| Finished::Items(work(progress)));
        self.job.as_mut().unwrap().originals_kept = originals_kept;
    }

    fn start_job(
        &mut self,
        ctx: &Context,
        title: &'static str,
        work: impl FnOnce(&Progress) -> Finished + Send + 'static,
    ) {
        let progress = Arc::new(Progress::default());
        let (tx, results) = mpsc::channel();
        let (p, ctx) = (progress.clone(), ctx.clone());
        std::thread::spawn(move || {
            let finished = work(&p);
            crate::store::job_done();
            let _ = tx.send(finished);
            ctx.request_repaint();
        });
        self.job = Some(Job { title, originals_kept: false, retry: None, progress, results });
    }

    fn start_password_job(&mut self, ctx: &Context, d: PasswordDialog) {
        let secret = SecretString::from(d.password.as_str().to_owned());
        let (mode, mut paths, delete, hide) = (d.mode, d.paths.clone(), d.delete, d.hide_name);
        // With several files, some may have worked, so there a plain report is better.
        let retry = (mode != Mode::Encrypt && paths.len() == 1).then_some(d);
        let (title, kept) = match mode {
            Mode::Encrypt => ("Encrypt", !delete),
            Mode::Decrypt => ("Decrypt", false),
            Mode::Peek => {
                let Some(path) = paths.pop() else { return };
                self.start_job(ctx, "Peek", move |progress| {
                    Finished::Opened(ops::View::open(&path, &secret, progress).map(Box::new))
                });
                self.job.as_mut().unwrap().retry = retry;
                return;
            }
        };
        self.start(ctx, title, kept, move |progress| {
            each(paths, progress, |path, progress| match mode {
                Mode::Encrypt => ops::encrypt(path, &secret, hide, delete, progress),
                _ => ops::decrypt(path, &secret, delete, progress),
            })
        });
        self.job.as_mut().unwrap().retry = retry;
    }

    fn start_slips(&mut self, ctx: &Context, d: PasswordDialog) {
        let (path, meant) = (d.paths[0].clone(), d.password.clone());
        self.start_job(ctx, "Finding the password", move |progress| {
            Finished::Slips(ops::try_slips(&path, &meant, progress))
        });
        self.job.as_mut().unwrap().retry = Some(d);
    }

    /// Back to the password window: the password was wrong, or slips were tried.
    fn ask_again(&mut self, mut d: PasswordDialog, finished: Finished) {
        d.error.clear();
        d.note.clear();
        d.try_slips = false;
        d.offer_slips = true;
        d.fresh = true;
        match finished {
            Finished::Slips(Ok(Some((password, why)))) => {
                d.password = password;
                d.offer_slips = false;
                d.note = format!(
                    "Found it! When this was encrypted, {why}. Tick Show password to see what was \
                     really typed, and write it down. Choose OK to go on."
                );
            }
            Finished::Slips(Ok(None)) => {
                d.error = "None of the common slips fit. Check the password above, or try another.".into();
            }
            Finished::Slips(Err(e)) => d.error = format!("{e:#}"),
            _ => d.error = "Wrong password.".into(),
        }
        self.dialog = Some(Dialog::Password(d));
    }

    fn poll_job(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        let finished = match job.results.try_recv() {
            Ok(finished) => finished,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Finished::Items(vec![Outcome {
                source: self.dir.clone(),
                result: Err(anyhow::anyhow!("The operation stopped unexpectedly")),
            }]),
        };
        let mut job = self.job.take().unwrap();
        let cancelled = job.progress.cancel.load(Relaxed);
        let ask_again = match &finished {
            Finished::Items(outcomes) => {
                matches!(outcomes.as_slice(), [Outcome { result: Err(e), .. }] if ops::is_wrong_password(e))
            }
            Finished::Opened(Err(e)) => ops::is_wrong_password(e),
            Finished::Slips(_) => true,
            _ => false,
        };
        if ask_again && !self.quitting && let Some(d) = job.retry.take() {
            self.ask_again(d, finished);
            return;
        }
        match finished {
            Finished::Items(outcomes) => self.items_finished(job, outcomes, cancelled),
            peek => {
                self.refresh();
                self.peek_finished(peek, cancelled);
            }
        }
        if self.quitting && self.job.is_none() && self.peek.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn items_finished(&mut self, job: Job, outcomes: Vec<Outcome>, cancelled: bool) {
        let (mut made, mut notes, mut failures) = (vec![], vec![], 0);
        for Outcome { source, result } in outcomes {
            let name = source.file_name().unwrap_or(source.as_os_str()).to_string_lossy().into_owned();
            match result {
                Ok(done) => {
                    notes.extend(done.warning.map(|w| format!("{name}: {w}")));
                    made.push(done.path);
                }
                Err(_) if cancelled => failures += 1,
                Err(e) => {
                    failures += 1;
                    notes.push(format!("{name}: {e:#}"));
                }
            }
        }
        self.refresh();
        self.status = match (cancelled, failures) {
            (true, _) => format!("{} cancelled. {} item(s) finished first.", job.title, made.len()),
            (_, 0) => format!("{} finished: {} item(s)", job.title, made.len()),
            _ => format!("{}: {} finished, {failures} failed", job.title, made.len()),
        };
        if job.originals_kept && !made.is_empty() {
            notes.push(
                "The original files are still here and anyone can read them. \
                 Once you are sure of your password, delete them."
                    .into(),
            );
        }
        self.select_paths(made);
        if !notes.is_empty() {
            let hidden = notes.len().saturating_sub(8);
            notes.truncate(8);
            if hidden > 0 {
                notes.push(format!("...and {hidden} more"));
            }
            self.message(job.title, notes.join("\n\n"), true);
        }
    }

    // ------------------------------------------------------------ drawing

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Closing mid-way would leave a half-written temporary file: cancel, then close.
        // A readable copy has to be locked away first.
        if ctx.input(|i| i.viewport().close_requested()) && (self.job.is_some() || self.peek.is_some()) {
            self.quitting = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            match &self.job {
                Some(job) => job.progress.cancel.store(true, Relaxed),
                None => self.lock_peek(&ctx),
            }
        }
        self.poll_job(&ctx);
        watch_caps_lock(&ctx);

        let focused = ctx.input(|i| i.focused);
        let idle = self.dialog.is_none() && self.job.is_none() && self.peek.is_none();
        if focused && !self.was_focused && idle && self.dir.is_dir() {
            let status = std::mem::take(&mut self.status);
            self.refresh();
            self.status = status;
        }
        self.was_focused = focused;

        let mut action = if idle { self.keyboard(&ctx) } else { None };
        let bar = |x, y| Frame::NONE.fill(theme::FACE).inner_margin(Margin::symmetric(x, y));
        Panel::top("menu").frame(bar(2, 1)).show_separator_line(false).show(ui, |ui| self.menu(ui, &mut action));
        Panel::top("tools").frame(bar(4, 2)).show_separator_line(false).show(ui, |ui| self.toolbar(ui, &mut action));
        Panel::top("address bar").frame(bar(4, 3)).show_separator_line(false).show(ui, |ui| self.address_bar(ui));
        Panel::bottom("status").frame(bar(2, 2)).show_separator_line(false).show(ui, |ui| self.status_bar(ui));
        Panel::left("tree")
            .frame(bar(2, 0))
            .show_separator_line(false)
            .default_size(210.0)
            .min_size(120.0)
            .show(ui, |ui| self.folder_tree(ui));
        CentralPanel::default().frame(bar(2, 0)).show(ui, |ui| self.file_list(ui, &mut action));

        if let Some(action) = action {
            self.run(action, &ctx);
        }
        self.dialogs(&ctx);
    }

    fn keyboard(&mut self, ctx: &Context) -> Option<Action> {
        if ctx.text_edit_focused() || Popup::is_any_open(ctx) {
            return None;
        }
        let pressed = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        for (modifiers, key, action) in [
            (Modifiers::ALT, Key::ArrowLeft, Action::Back),
            (Modifiers::ALT, Key::ArrowRight, Action::Forward),
            (Modifiers::ALT, Key::ArrowUp, Action::Up),
            (Modifiers::COMMAND, Key::A, Action::SelectAll),
            (Modifiers::COMMAND, Key::E, Action::Encrypt),
            (Modifiers::COMMAND, Key::D, Action::Decrypt),
            (Modifiers::COMMAND, Key::P, Action::Peek),
            (Modifiers::COMMAND, Key::N, Action::NewFolder),
            (Modifiers::NONE, Key::F2, Action::Rename),
            (Modifiers::NONE, Key::Delete, Action::Delete),
            (Modifiers::NONE, Key::Backspace, Action::Up),
            (Modifiers::NONE, Key::F5, Action::Refresh),
        ] {
            if pressed(modifiers, key) {
                return Some(action);
            }
        }
        // Enter belongs to a focused button, if there is one.
        if ctx.memory(|m| m.focused()).is_none() && pressed(Modifiers::NONE, Key::Enter) {
            return Some(Action::Open);
        }
        let last = self.entries.len().checked_sub(1)?;
        for shift in [Modifiers::SHIFT, Modifiers::NONE] {
            for (key, target) in [
                (Key::ArrowDown, self.cursor + usize::from(!self.selected.is_empty())),
                (Key::ArrowUp, self.cursor.saturating_sub(1)),
                (Key::PageDown, self.cursor + 15),
                (Key::PageUp, self.cursor.saturating_sub(15)),
                (Key::Home, 0),
                (Key::End, last),
            ] {
                if pressed(shift, key) {
                    let target = target.min(last);
                    self.selected.clear();
                    self.click(target, shift);
                    self.scroll_to = Some(target);
                }
            }
        }
        None
    }

    fn menu(&self, ui: &mut Ui, action: &mut Option<Action>) {
        let mut item = |ui: &mut Ui, label: &str, keys: &str, what: Action| {
            if ui.add_enabled(self.can(what), Button::new(label).shortcut_text(keys)).clicked() {
                *action = Some(what);
                ui.close();
            }
        };
        MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                ui.set_min_width(170.0);
                item(ui, "Open", "Enter", Action::Open);
                item(ui, "New Folder...", "Ctrl+N", Action::NewFolder);
                item(ui, "Rename...", "F2", Action::Rename);
                item(ui, "Delete...", "Del", Action::Delete);
                ui.separator();
                item(ui, "Encrypt...", "Ctrl+E", Action::Encrypt);
                item(ui, "Decrypt...", "Ctrl+D", Action::Decrypt);
                item(ui, "Peek...", "Ctrl+P", Action::Peek);
                ui.separator();
                item(ui, "Compress...", "", Action::Compress);
                item(ui, "Extract", "", Action::Extract);
                ui.separator();
                item(ui, "Split...", "", Action::Split);
                item(ui, "Join pieces", "", Action::Join);
                ui.separator();
                item(ui, "Exit", "", Action::Exit);
            });
            ui.menu_button("Edit", |ui| item(ui, "Select All", "Ctrl+A", Action::SelectAll));
            ui.menu_button("View", |ui| {
                ui.set_min_width(170.0);
                let label = if self.show_hidden { "Hide hidden files" } else { "Show hidden files" };
                item(ui, label, "", Action::ToggleHidden);
                item(ui, "Refresh", "F5", Action::Refresh);
            });
            ui.menu_button("Go", |ui| {
                ui.set_min_width(170.0);
                item(ui, "Back", "Alt+Left", Action::Back);
                item(ui, "Forward", "Alt+Right", Action::Forward);
                item(ui, "Up One Level", "Backspace", Action::Up);
            });
            ui.menu_button("Help", |ui| item(ui, "About Rasher Crypt", "", Action::About));
        });
    }

    fn toolbar(&self, ui: &mut Ui, action: &mut Option<Action>) {
        theme::groove(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (icon, label, tip, what) in [
                (Icon::Back, "Back", "Go back", Action::Back),
                (Icon::Forward, "Forward", "Go forward", Action::Forward),
                (Icon::Up, "Up", "Up one level", Action::Up),
                (Icon::Refresh, "Refresh", "Read this folder again", Action::Refresh),
                (Icon::Encrypt, "Encrypt", "Lock the selected items with a password", Action::Encrypt),
                (Icon::Decrypt, "Decrypt", "Unlock the selected .age files", Action::Decrypt),
                (Icon::Peek, "Peek", "Look at an encrypted file, then lock it again", Action::Peek),
                (Icon::Compress, "Compress", "Pack the selected items, in pieces if you like", Action::Compress),
                (Icon::Extract, "Extract", "Unpack the selected zip or tar files", Action::Extract),
                (Icon::Split, "Split", "Cut a file into smaller pieces", Action::Split),
                (Icon::Join, "Join", "Put the pieces of a file back together", Action::Join),
            ] {
                if matches!(what, Action::Encrypt | Action::Compress | Action::Split) {
                    theme::tool_separator(ui);
                }
                if theme::tool(ui, &self.icons, icon, label, tip, self.can(what)) {
                    *action = Some(what);
                }
            }
        });
        theme::groove(ui);
    }

    fn address_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let label = ui.label("Address");
            let width = ui.available_width() - 90.0;
            let field = theme::text_field(ui, &mut self.address, Id::unique(ADDRESS_ID), width, false)
                .labelled_by(label.id);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if theme::button(ui, "Go", true).clicked() || enter {
                let typed = self.address.trim();
                let path = match (typed.strip_prefix('~'), dirs::home_dir()) {
                    (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
                    _ => self.dir.join(typed),
                };
                self.go(path);
                self.address = self.dir.display().to_string();
            }
        });
    }

    fn status_bar(&self, ui: &mut Ui) {
        let count = match self.selected.len() {
            0 => format!("{} object(s)", self.entries.len()),
            n => format!("{n} object(s) selected"),
        };
        let size: u64 =
            self.entries.iter().filter(|e| self.selected.contains(&e.path)).map(|e| e.size).sum();
        let size = if size > 0 { format_size(size) } else { String::new() };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let mut x = row.left();
        let rest = (row.width() - 270.0).max(0.0);
        for (text, width) in [(&count, 160.0), (&size, 110.0), (&self.status, rest)] {
            let r = Rect::from_min_size(pos2(x, row.top()), vec2(width - 2.0, row.height()));
            theme::thin_sunken(ui.painter(), r);
            ui.painter_at(r).text(
                r.left_center() + vec2(5.0, 0.0),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(13.0),
                Color32::BLACK,
            );
            x += width;
        }
    }

    // ------------------------------------------------------------ folder tree

    fn folder_tree(&mut self, ui: &mut Ui) {
        let mut target = None;
        theme::well(ui, Color32::WHITE, |ui| {
            ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (name, path, icon) in self.places.clone() {
                    self.tree_node(ui, &name, &path, icon, 0, &mut target);
                }
            });
        });
        if let Some(dir) = target {
            self.go(dir);
        }
    }

    fn tree_node(
        &mut self,
        ui: &mut Ui,
        name: &str,
        path: &Path,
        icon: Icon,
        depth: usize,
        target: &mut Option<PathBuf>,
    ) {
        let open = self.expanded.contains(path);
        let font = FontId::proportional(13.0);
        let text_width = ui.painter().layout_no_wrap(name.into(), font.clone(), Color32::BLACK).size().x;
        let indent = depth as f32 * 16.0;
        let (rect, row) = ui.allocate_exact_size(vec2(indent + 46.0 + text_width, 19.0), Sense::click());
        row.widget_info(|| WidgetInfo::selected(accesskit::Role::TreeItem, true, open, format!("Folder {name}")));
        let toggle = Rect::from_center_size(
            pos2(rect.left() + indent + 9.0, rect.center().y.floor() + 0.5),
            Vec2::splat(9.0),
        );
        let on_toggle = |p: Option<Pos2>| p.is_some_and(|p| toggle.expand(4.0).contains(p));
        if row.double_clicked() || (row.clicked() && on_toggle(row.interact_pointer_pos())) {
            if !self.expanded.remove(path) {
                self.tree.remove(path);
                self.expanded.insert(path.to_path_buf());
            }
        } else if row.clicked() {
            *target = Some(path.to_path_buf());
        }

        let children = if open { self.subfolders(path) } else { vec![] };
        let p = ui.painter();
        if !open || !children.is_empty() {
            p.rect_filled(toggle, 0.0, Color32::WHITE);
            p.rect_stroke(toggle, 0.0, Stroke::new(1.0, theme::SHADOW), StrokeKind::Inside);
            let c = toggle.center();
            let line = Stroke::new(1.0, Color32::BLACK);
            p.hline(c.x - 2.5..=c.x + 2.5, c.y, line);
            if !open {
                p.vline(c.x, c.y - 2.5..=c.y + 2.5, line);
            }
        }
        let at = Rect::from_min_size(pos2(rect.left() + indent + 19.0, rect.top() + 1.0), Vec2::splat(16.0));
        self.icons.paint(p, icon, at, 1.0);
        let label = Rect::from_min_max(pos2(at.right() + 3.0, rect.top() + 1.0), rect.max - vec2(2.0, 1.0));
        let here = path == self.dir;
        if here {
            p.rect_filled(label, 0.0, theme::NAVY);
        }
        let color = if here { Color32::WHITE } else { Color32::BLACK };
        p.text(label.left_center() + vec2(3.0, 0.0), Align2::LEFT_CENTER, name, font, color);

        for child in children {
            let name = child.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.tree_node(ui, &name, &child, Icon::Folder, depth + 1, target);
        }
    }

    fn subfolders(&mut self, path: &Path) -> Vec<PathBuf> {
        if let Some(known) = self.tree.get(path) {
            return known.clone();
        }
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| self.show_hidden || !is_hidden(e))
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .collect();
        dirs.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
        self.tree.insert(path.to_path_buf(), dirs.clone());
        dirs
    }

    // ------------------------------------------------------------ file list

    fn file_list(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let area = ui.available_rect_before_wrap();
        // Lies under the rows, so it only gets clicks on empty space.
        let empty = ui.interact(area, Id::unique("empty space"), Sense::click());
        if empty.clicked() {
            self.selected.clear();
        }
        empty.context_menu(|ui| {
            for (label, what) in [("New Folder...", Action::NewFolder), ("Refresh", Action::Refresh)] {
                if ui.button(label).clicked() {
                    *action = Some(what);
                    ui.close();
                }
            }
        });
        let mut sort = None;
        let mut clicked = None;
        let scroll_to = self.scroll_to.take();
        theme::well(ui, Color32::WHITE, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut table = TableBuilder::new(ui)
                .id_salt("files")
                .sense(Sense::click())
                .auto_shrink(false)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::initial(270.0).at_least(80.0).resizable(true).clip(true))
                .column(Column::initial(90.0).at_least(50.0).resizable(true).clip(true))
                .column(Column::initial(140.0).at_least(50.0).resizable(true).clip(true))
                .column(Column::remainder().at_least(80.0).clip(true));
            if let Some(row) = scroll_to {
                table = table.scroll_to_row(row, None);
            }
            table
                .header(21.0, |mut header| {
                    for (label, by) in [
                        ("Name", SortBy::Name),
                        ("Size", SortBy::Size),
                        ("Type", SortBy::Kind),
                        ("Modified", SortBy::Modified),
                    ] {
                        header.col(|ui| {
                            if column_header(ui, label, (self.sort.0 == by).then_some(self.sort.1)) {
                                sort = Some(by);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(19.0, self.entries.len(), |mut row| {
                        let i = row.index();
                        let e = &self.entries[i];
                        let selected = self.selected.contains(&e.path);
                        row.set_selected(selected);
                        let color = if selected { Color32::WHITE } else { Color32::BLACK };
                        let text = |ui: &mut Ui, s: String| {
                            ui.add_space(5.0);
                            ui.add(Label::new(RichText::new(s).color(color)).truncate());
                        };
                        row.col(|ui| {
                            ui.add_space(3.0);
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            self.icons.paint(ui.painter(), e.icon, r, 1.0);
                            text(ui, e.name.clone());
                        });
                        row.col(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let size = if e.is_dir { String::new() } else { format_size(e.size) };
                                text(ui, size);
                            });
                        });
                        row.col(|ui| text(ui, e.kind.clone()));
                        row.col(|ui| {
                            let when = e.modified.map(DateTime::<Local>::from);
                            text(ui, when.map_or(String::new(), |t| t.format("%Y-%m-%d %H:%M").to_string()));
                        });
                        let resp = row.response();
                        if resp.double_clicked() {
                            clicked = Some((i, Modifiers::NONE));
                            *action = Some(Action::Open);
                        } else if resp.clicked() {
                            clicked = Some((i, resp.ctx.input(|i| i.modifiers)));
                        } else if resp.secondary_clicked() && !selected {
                            clicked = Some((i, Modifiers::NONE));
                        }
                        resp.context_menu(|ui| {
                            ui.set_min_width(140.0);
                            for (label, what) in [
                                ("Open", Action::Open),
                                ("Encrypt...", Action::Encrypt),
                                ("Decrypt...", Action::Decrypt),
                                ("Peek...", Action::Peek),
                                ("Compress...", Action::Compress),
                                ("Extract", Action::Extract),
                                ("Split...", Action::Split),
                                ("Join pieces", Action::Join),
                                ("Rename...", Action::Rename),
                                ("Delete...", Action::Delete),
                            ] {
                                if matches!(what, Action::Encrypt | Action::Compress | Action::Split | Action::Rename) {
                                    ui.separator();
                                }
                                if ui.add_enabled(self.can(what), Button::new(label)).clicked() {
                                    *action = Some(what);
                                    ui.close();
                                }
                            }
                        });
                    });
                });
        });
        if let Some((i, modifiers)) = clicked {
            // A double click must end with exactly that row selected.
            if matches!(action, Some(Action::Open)) {
                self.selected.clear();
            }
            self.click(i, modifiers);
        }
        if let Some(by) = sort {
            self.sort = (by, if self.sort.0 == by { !self.sort.1 } else { true });
            self.resort();
        }
    }

    // ------------------------------------------------------------ dialogs

    fn dialogs(&mut self, ctx: &Context) {
        if let Some(job) = &self.job {
            let progress = &job.progress;
            let cancelling = progress.cancel.load(Relaxed);
            let mut cancel = theme::dialog(ctx, job.title, 380.0, |ui| {
                let label = if cancelling { "Cancelling...".into() } else { progress.label() };
                ui.add(Label::new(label).truncate());
                ui.add_space(6.0);
                let (done, total) = (progress.done.load(Relaxed), progress.total.load(Relaxed));
                theme::progress_bar(ui, done as f32 / total.max(1) as f32);
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    if theme::button(ui, "Cancel", !cancelling).clicked() {
                        progress.cancel.store(true, Relaxed);
                    }
                });
            });
            cancel &= !cancelling;
            if cancel {
                progress.cancel.store(true, Relaxed);
            }
            return;
        }
        match self.dialog.take() {
            None => self.peek_dialog(ctx),
            Some(Dialog::File(d)) => self.file_dialog(ctx, d),
            Some(Dialog::Confirm { then, shown }) => self.confirm_dialog(ctx, then, shown),
            Some(Dialog::Message { title, text, warn }) => {
                let mut ok = false;
                let closed = theme::dialog(ctx, title, 420.0, |ui| {
                    ui.horizontal_top(|ui| {
                        let icon = if warn { Icon::Warning } else { Icon::LockedFolder };
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                        self.icons.paint(ui.painter(), icon, r, 1.0);
                        ui.add_space(8.0);
                        ui.add(Label::new(text.as_str()).wrap());
                    });
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| ok = theme::button(ui, "OK", true).clicked());
                    ok |= ui.input(|i| i.key_pressed(Key::Enter));
                });
                if !closed && !ok {
                    self.dialog = Some(Dialog::Message { title, text, warn });
                }
            }
            Some(Dialog::Password(mut d)) => {
                // Enter means OK wherever the focus is (except on Cancel). Taken before the
                // widgets see it, or it would flip whichever checkbox has the focus.
                let mut ok = !d.cancel_focused && take_enter(ctx);
                let mut cancel = false;
                let title = d.mode.title();
                cancel |= theme::dialog(ctx, title, 400.0, |ui| password_form(ui, &mut d, &mut ok, &mut cancel));
                ok |= d.try_slips;
                if ok {
                    d.error = match d.mode {
                        _ if d.password.is_empty() => "Please type a password.",
                        Mode::Encrypt if d.password != d.again => "The two passwords are not the same.",
                        _ => "",
                    }
                    .into();
                }
                let go = ok && d.error.is_empty();
                if go || cancel {
                    forget_typing(ctx);
                }
                if go && !cancel {
                    if d.try_slips {
                        self.start_slips(ctx, d);
                    } else {
                        self.confirm_or_submit(ctx, Dialog::Password(d));
                    }
                } else if !cancel {
                    self.dialog = Some(Dialog::Password(d));
                }
            }
            Some(Dialog::Pack(mut d)) => {
                let mut ok = !d.cancel_focused && !Popup::is_any_open(ctx) && take_enter(ctx);
                let mut cancel = false;
                cancel |= theme::dialog(ctx, d.title(), 430.0, |ui| d.form(ui, &mut ok, &mut cancel));
                let checked = d.check();
                if cancel || (ok && checked.is_ok()) {
                    forget_typing(ctx);
                }
                match (cancel, ok, checked) {
                    (true, ..) => {}
                    (_, true, Ok(())) => self.confirm_or_submit(ctx, Dialog::Pack(d)),
                    (_, clicked, checked) => {
                        if clicked {
                            d.set_error(checked.err().unwrap_or_default());
                        }
                        self.dialog = Some(Dialog::Pack(d));
                    }
                }
            }
        }
    }
}

fn unseen_password(dialog: &Dialog) -> Option<&str> {
    match dialog {
        Dialog::Password(d) => d.unseen_password(),
        Dialog::Pack(d) => d.unseen_password(),
        _ => None,
    }
}

impl App {
    /// Typing a password twice does not catch the same slip made twice. Before the
    /// originals go, offer a look at what was really typed.
    fn confirm_or_submit(&mut self, ctx: &Context, dialog: Dialog) {
        if unseen_password(&dialog).is_some() {
            self.dialog = Some(Dialog::Confirm { then: Box::new(dialog), shown: false });
        } else {
            self.submit(ctx, dialog);
        }
    }

    fn submit(&mut self, ctx: &Context, dialog: Dialog) {
        match dialog {
            Dialog::Password(d) => self.start_password_job(ctx, d),
            Dialog::Pack(d) => {
                let title = d.title();
                let (work, reminder) = d.into_work();
                self.start(ctx, title, reminder, work);
            }
            other => self.dialog = Some(other),
        }
    }

    fn confirm_dialog(&mut self, ctx: &Context, then: Box<Dialog>, mut shown: bool) {
        let password = unseen_password(&then).unwrap_or_default();
        let enter = take_enter(ctx);
        let (mut go, mut back) = (enter && shown, false);
        shown |= enter;
        back |= theme::dialog(ctx, "Check your password", 420.0, |ui| {
            ui.add(
                Label::new(
                    "The original will be deleted, so this password will be the only way back. If your \
                     fingers slipped the same way both times, you would be locked out.",
                )
                .wrap(),
            );
            ui.add_space(8.0);
            if shown {
                ui.label("This is what you typed:");
                theme::well(ui, Color32::WHITE, |ui| {
                    ui.set_width(ui.available_width() - 4.0);
                    // Monospace tells l, I and 1 apart.
                    let text = RichText::new(password).font(FontId::monospace(16.0));
                    ui.add(Label::new(text).wrap());
                });
                if password.trim() != password {
                    ui.label("Note: it starts or ends with a space.");
                }
            } else {
                ui.label("Take a look at it, unless someone is watching your screen.");
            }
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                back |= theme::button(ui, "Go back", true).clicked();
                if shown {
                    go |= theme::button(ui, "Yes, that is right", true).clicked();
                } else {
                    go |= theme::button(ui, "Skip", true).clicked();
                    shown |= theme::button(ui, "Show it", true).clicked();
                }
            });
        });
        if back {
            self.dialog = Some(*then);
        } else if go {
            self.submit(ctx, *then);
        } else {
            self.dialog = Some(Dialog::Confirm { then, shown });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn take_enter(ctx: &Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
}

/// The text boxes keep an undo history, which would hold the password.
fn forget_typing(ctx: &Context) {
    for id in password_ids() {
        if let Some(mut state) = TextEdit::load_state(ctx, id) {
            state.clear_undoer();
        }
    }
    // Caps Lock may be off again by the next time a password is typed.
    ctx.data_mut(|d| d.remove::<bool>(Id::unique("caps lock")));
}

/// Capitals without Shift, or small letters with it, mean that Caps Lock is on.
fn watch_caps_lock(ctx: &Context) {
    let on = ctx.input(|i| {
        let (mut shift, mut on) = (i.modifiers.shift, None);
        for event in &i.events {
            match event {
                Event::Key { modifiers, pressed: true, .. } => shift = modifiers.shift,
                Event::Text(text) => {
                    if let [c] = text.as_bytes()
                        && c.is_ascii_alphabetic()
                    {
                        on = Some(c.is_ascii_uppercase() != shift);
                    }
                }
                _ => {}
            }
        }
        on
    });
    if let Some(on) = on {
        ctx.data_mut(|d| d.insert_temp(Id::unique("caps lock"), on));
    }
}

fn caps_warning(ui: &mut Ui) {
    if ui.data(|d| d.get_temp(Id::unique("caps lock"))).unwrap_or(false) {
        ui.colored_label(theme::ERROR, "Caps Lock seems to be on.");
    }
}

fn ok_cancel(ui: &mut Ui, ok: &mut bool, cancel: &mut bool, cancel_focused: &mut bool) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let button = theme::button(ui, "Cancel", true);
        *cancel_focused = button.has_focus();
        *cancel = button.clicked();
        *ok |= theme::button(ui, "OK", true).clicked();
    });
}

fn password_form(ui: &mut Ui, d: &mut PasswordDialog, ok: &mut bool, cancel: &mut bool) {
    let encrypting = d.mode == Mode::Encrypt;
    let what = match d.paths.as_slice() {
        [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        many => format!("{} items", many.len()),
    };
    ui.add(Label::new(format!("{}: {what}", d.mode.title())).truncate());
    ui.add_space(8.0);
    let [first, second] = password_ids();
    egui::Grid::new("passwords").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        let mut field = |label: &str, text: &mut String, id: Id| {
            let label = ui.label(label);
            let r = theme::text_field(ui, text, id, 260.0, !d.show).labelled_by(label.id);
            ui.end_row();
            r
        };
        let r = field("Password:", &mut d.password, first);
        if std::mem::take(&mut d.fresh) {
            r.request_focus();
        }
        if encrypting {
            field("Type it again:", &mut d.again, second);
        }
    });
    ui.add_space(4.0);
    caps_warning(ui);
    theme::checkbox(ui, &mut d.show, "Show password");
    if encrypting {
        theme::checkbox(ui, &mut d.hide_name, "Hide the name (the file will be called \"Locked\")");
        theme::checkbox(ui, &mut d.delete, "Delete the original after checking the encrypted copy");
        ui.add_space(6.0);
        ui.add(
            Label::new(
                "If you forget this password, the files are gone for good. Nobody can recover them. \
                 A few random words make a strong password that is easy to remember.",
            )
            .wrap(),
        );
    } else if d.mode == Mode::Decrypt {
        theme::checkbox(ui, &mut d.delete, "Delete the encrypted copy afterwards");
    } else {
        ui.add_space(6.0);
        ui.add(
            Label::new(
                "Opens a private temporary copy in its usual program, and deletes the copy when you \
                 are done. That program may still remember the file name, or keep a copy of its own.",
            )
            .wrap(),
        );
    }
    if !d.error.is_empty() {
        ui.add_space(4.0);
        ui.colored_label(theme::ERROR, &d.error);
    }
    if !d.note.is_empty() {
        ui.add_space(6.0);
        ui.add(Label::new(&d.note).wrap());
    }
    if d.offer_slips {
        ui.add_space(6.0);
        ui.add(
            Label::new(
                "If you are sure of it, your fingers may have slipped when you encrypted this. Type what \
                 you meant above, and this tries it with Caps Lock on, hands one key over, and so on.",
            )
            .wrap(),
        );
        ui.add_space(2.0);
        d.try_slips = theme::button(ui, "Try common typing slips", true).clicked();
    }
    ui.add_space(10.0);
    ok_cancel(ui, ok, cancel, &mut d.cancel_focused);
}

fn column_header(ui: &mut Ui, label: &str, sorted: Option<bool>) -> bool {
    let rect = ui.max_rect();
    let resp = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::ColumnHeader, true, label));
    let p = ui.painter();
    p.rect_filled(rect, 0.0, theme::FACE);
    if resp.is_pointer_button_down_on() {
        theme::thin_sunken(p, rect);
    } else {
        theme::raised(p, rect);
    }
    let text = p.text(
        rect.left_center() + vec2(6.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        Color32::BLACK,
    );
    if let Some(ascending) = sorted {
        let c = pos2(text.right() + 12.0, rect.center().y);
        let d = if ascending { 2.5 } else { -2.5 };
        let points = vec![c + vec2(-4.0, d), c + vec2(4.0, d), c + vec2(0.0, -d)];
        p.add(Shape::convex_polygon(points, theme::SHADOW, Stroke::NONE));
    }
    resp.clicked()
}

// ---------------------------------------------------------------- helpers

/// Run `work` on each path. One failure does not stop the rest; cancelling does.
fn each(
    paths: Vec<PathBuf>,
    progress: &Progress,
    work: impl Fn(&Path, &Progress) -> anyhow::Result<Done>,
) -> Vec<Outcome> {
    let mut out = Vec::new();
    for source in paths {
        if progress.cancel.load(Relaxed) {
            break;
        }
        out.push(Outcome { result: work(&source, progress), source });
    }
    out
}

fn entry(path: PathBuf) -> Entry {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // Follows links; a broken link still gets listed.
    let meta = std::fs::metadata(&path).ok();
    let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
    let piece_of = if is_dir { None } else { ops::payload_name(&path).map(|n| path.with_file_name(n)) };
    let (icon, kind) = if is_dir {
        (Icon::Folder, "File Folder".into())
    } else if let Some(whole) = &piece_of {
        let locked = ops::is_encrypted(whole);
        (if locked { Icon::LockedPiece } else { Icon::Piece }, if locked { "Encrypted Piece" } else { "Piece" }.into())
    } else if name.to_lowercase().ends_with(ops::FOLDER_SUFFIX) {
        (Icon::LockedFolder, "Encrypted Folder".into())
    } else if ops::is_encrypted(&path) {
        (Icon::LockedFile, "Encrypted File".into())
    } else if ops::is_archive(&path) {
        (Icon::Zip, "Compressed Archive".into())
    } else {
        let kind = match path.extension() {
            Some(ext) => format!("{} File", ext.to_string_lossy().to_uppercase()),
            None => "File".into(),
        };
        (Icon::File, kind)
    };
    Entry {
        size: meta.as_ref().filter(|_| !is_dir).map_or(0, |m| m.len()),
        modified: meta.and_then(|m| m.modified().ok()),
        path,
        name,
        is_dir,
        kind,
        icon,
        piece_of,
    }
}

#[cfg(windows)]
fn is_hidden(e: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 2;
    e.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN != 0)
}

#[cfg(not(windows))]
fn is_hidden(e: &std::fs::DirEntry) -> bool {
    e.file_name().as_encoded_bytes().starts_with(b".")
}

fn root_dir() -> PathBuf {
    PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" })
}

/// The top level of the folder tree.
fn places() -> Vec<(String, PathBuf, Icon)> {
    let mut out = Vec::new();
    let mut add = |name: &str, path: Option<PathBuf>, icon| {
        if let Some(path) = path.filter(|p| p.is_dir()) {
            out.push((name.to_owned(), path, icon));
        }
    };
    add("Home", dirs::home_dir(), Icon::Home);
    add("Desktop", dirs::desktop_dir(), Icon::Folder);
    add("Documents", dirs::document_dir(), Icon::Folder);
    add("Downloads", dirs::download_dir(), Icon::Folder);
    add("Pictures", dirs::picture_dir(), Icon::Folder);
    if cfg!(windows) {
        for letter in 'A'..='Z' {
            add(&format!("Drive ({letter}:)"), Some(format!("{letter}:\\").into()), Icon::Drive);
        }
    } else {
        add("Computer", Some("/".into()), Icon::Drive);
        add("Volumes", Some("/Volumes".into()), Icon::Drive);
        for base in ["/media", "/run/media"] {
            let user = dirs::home_dir().and_then(|h| Some(Path::new(base).join(h.file_name()?)));
            for drive in user.and_then(|u| std::fs::read_dir(u).ok()).into_iter().flatten().flatten() {
                add(&drive.file_name().to_string_lossy(), Some(drive.path()), Icon::Drive);
            }
        }
    }
    out
}

fn format_size(bytes: u64) -> String {
    let digits = bytes.div_ceil(1024).to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out + " KB"
}

#[cfg(test)]
mod tests;
