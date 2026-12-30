//! New folder, rename, delete, Peek, and cleaning up after an interruption.

use super::*;
use crate::store;

pub enum FileDialog {
    /// Rename the given item, or make a new folder if there is none.
    Name { rename: Option<PathBuf>, text: String, error: String, fresh: bool, cancel_focused: bool },
    Delete { paths: Vec<PathBuf>, forever: bool, cancel_focused: bool },
    Leftovers(Vec<PathBuf>),
}

/// The file being peeked at.
pub struct Peek {
    pub view: ops::View,
    pub changed: bool,
}

fn show_name(paths: &[PathBuf]) -> String {
    match paths {
        [one] => format!("\"{}\"", one.file_name().unwrap_or_default().to_string_lossy()),
        many => format!("these {} items", many.len()),
    }
}

/// Hand a file to its usual program. Tests must not start any.
pub fn launch(path: &Path) -> std::io::Result<()> {
    if cfg!(test) { Ok(()) } else { open::that_detached(path) }
}

fn to_trash(path: &Path) -> anyhow::Result<()> {
    #[allow(unused_mut)]
    let mut trash = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    {
        // The other way remote-controls Finder, which needs an extra permission.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        trash.set_delete_method(DeleteMethod::NsFileManager);
    }
    trash.delete(path).map_err(|e| {
        anyhow::anyhow!("Could not be moved to the trash. Some drives have none. ({e})")
    })
}

fn rename(from: &Path, name: &str) -> Result<PathBuf, String> {
    ops::check_name(name).map_err(|e| e.to_string())?;
    let to = from.with_file_name(name);
    let old = from.file_name().unwrap_or_default().to_string_lossy();
    if old == name {
        return Ok(to);
    }
    // Where "a" and "A" are the same file, changing only the case must still work.
    let only_case = !cfg!(target_os = "linux") && old.to_lowercase() == name.to_lowercase();
    if !only_case && std::fs::symlink_metadata(&to).is_ok() {
        return Err("Something with that name already exists here.".into());
    }
    std::fs::rename(from, &to).map_err(|e| e.to_string())?;
    Ok(to)
}

impl App {
    pub fn ask_new_folder(&mut self) {
        let text = "New Folder".into();
        self.dialog = Some(Dialog::File(FileDialog::Name {
            rename: None,
            text,
            error: String::new(),
            fresh: true,
            cancel_focused: false,
        }));
    }

    pub fn ask_rename(&mut self) {
        let Some(path) = self.selection().pop() else { return };
        let text = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.dialog = Some(Dialog::File(FileDialog::Name {
            rename: Some(path),
            text,
            error: String::new(),
            fresh: true,
            cancel_focused: false,
        }));
    }

    pub fn ask_delete(&mut self) {
        let paths = self.selection();
        self.dialog =
            Some(Dialog::File(FileDialog::Delete { paths, forever: false, cancel_focused: false }));
    }

    pub fn find_leftovers(&mut self) {
        let found = store::leftovers();
        if !found.is_empty() {
            self.dialog = Some(Dialog::File(FileDialog::Leftovers(found)));
        }
    }

    pub fn file_dialog(&mut self, ctx: &Context, dialog: FileDialog) {
        match dialog {
            FileDialog::Name { rename: from, mut text, mut error, mut fresh, mut cancel_focused } => {
                let (mut ok, mut cancel) = (!cancel_focused && take_enter(ctx), false);
                let title = if from.is_some() { "Rename" } else { "New Folder" };
                cancel |= theme::dialog(ctx, title, 380.0, |ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label("Name:");
                        let r = theme::text_field(ui, &mut text, Id::unique("file name"), 290.0, false)
                            .labelled_by(label.id);
                        if fresh {
                            fresh = !r.has_focus();
                            r.request_focus();
                        }
                    });
                    if !error.is_empty() {
                        ui.colored_label(theme::ERROR, &error);
                    }
                    ui.add_space(10.0);
                    ok_cancel(ui, &mut ok, &mut cancel, &mut cancel_focused);
                });
                if cancel {
                    return;
                }
                if ok {
                    let name = text.trim();
                    let result = match &from {
                        Some(from) => rename(from, name),
                        None => ops::check_name(name).map_err(|e| e.to_string()).and_then(|_| {
                            let path = self.dir.join(name);
                            match std::fs::create_dir(&path) {
                                Ok(()) => Ok(path),
                                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                                    Err("Something with that name already exists here.".into())
                                }
                                Err(e) => Err(e.to_string()),
                            }
                        }),
                    };
                    match result {
                        Ok(path) => {
                            self.refresh();
                            self.select_paths([path]);
                            return;
                        }
                        Err(e) => error = e,
                    }
                }
                let again = FileDialog::Name { rename: from, text, error, fresh, cancel_focused };
                self.dialog = Some(Dialog::File(again));
            }
            FileDialog::Delete { paths, mut forever, mut cancel_focused } => {
                let (mut ok, mut cancel) = (!cancel_focused && take_enter(ctx), false);
                cancel |= theme::dialog(ctx, "Delete", 400.0, |ui| {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                        self.icons.paint(ui.painter(), Icon::Warning, r, 1.0);
                        ui.add_space(8.0);
                        let what = show_name(&paths);
                        let text = if forever {
                            format!(
                                "Delete {what} for good? This cannot be undone. Special recovery \
                                 tools may still find traces on the disk."
                            )
                        } else {
                            format!(
                                "Move {what} to the trash? Until the trash is emptied, anyone using \
                                 this computer can open it there."
                            )
                        };
                        ui.add(Label::new(text).wrap());
                    });
                    ui.add_space(8.0);
                    theme::checkbox(ui, &mut forever, "Delete for good, not to the trash");
                    ui.add_space(10.0);
                    ok_cancel(ui, &mut ok, &mut cancel, &mut cancel_focused);
                });
                if cancel {
                } else if ok {
                    self.start(ctx, "Delete", false, move |progress| {
                        each(paths, progress, |path, _| {
                            if forever { store::remove(path)? } else { to_trash(path)? }
                            Ok(Done { path: path.into(), warning: None })
                        })
                    });
                } else {
                    let again = FileDialog::Delete { paths, forever, cancel_focused };
                    self.dialog = Some(Dialog::File(again));
                }
            }
            FileDialog::Leftovers(paths) => {
                let (mut delete, mut show, mut later) = (false, false, false);
                later |= theme::dialog(ctx, "Unfinished business", 450.0, |ui| {
                    ui.add(
                        Label::new(
                            "Rasher Crypt was interrupted last time and left these temporary copies \
                             behind. They may be readable by anyone using this computer. If you were \
                             changing a file you had peeked at, choose Show and rescue it first.",
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                    for path in paths.iter().take(6) {
                        ui.add(Label::new(path.display().to_string()).truncate());
                    }
                    if paths.len() > 6 {
                        ui.label(format!("...and {} more", paths.len() - 6));
                    }
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        later |= theme::button(ui, "Later", true).clicked();
                        show = theme::button(ui, "Show", true).clicked();
                        delete = theme::button(ui, "Delete them", true).clicked();
                    });
                });
                if delete {
                    let failed: Vec<_> = paths
                        .iter()
                        .filter_map(|p| Some(format!("{}: {}", p.display(), store::remove(p).err()?)))
                        .collect();
                    store::leftovers(); // also drops records that are no longer needed
                    self.refresh();
                    if failed.is_empty() {
                        self.status = "Leftovers deleted".into();
                    } else {
                        self.message("Could not delete everything", failed.join("\n\n"), true);
                    }
                } else if show {
                    let first = &paths[0];
                    let files = first.join("files");
                    let target = if files.is_dir() { files } else { first.clone() };
                    let folder = if target.is_dir() { Some(target) } else { first.parent().map(Into::into) };
                    self.show_hidden = true;
                    self.go(folder.unwrap_or_else(root_dir));
                } else if !later {
                    self.dialog = Some(Dialog::File(FileDialog::Leftovers(paths)));
                }
            }
        }
    }

    // ------------------------------------------------------------ Peek

    /// Shown for as long as a readable copy exists.
    pub fn peek_dialog(&mut self, ctx: &Context) {
        let Some(peek) = &mut self.peek else { return };
        let name = peek.view.name();
        let (mut lock, mut reopen, mut save, mut discard) = (false, false, false, false);
        if peek.changed {
            let back = theme::dialog(ctx, "Save your changes?", 430.0, |ui| {
                let text = if peek.view.can_save {
                    format!("You changed \"{name}\". Save the changes into the encrypted file?")
                } else {
                    format!(
                        "You changed \"{name}\", but it came from pieces, so the changes cannot be \
                         saved back. Go back and copy it somewhere else if you want to keep them."
                    )
                };
                ui.add(Label::new(text).wrap());
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    save = theme::button(ui, "Save", peek.view.can_save).clicked();
                    discard = theme::button(ui, "Discard changes", true).clicked();
                    if theme::button(ui, "Go back", true).clicked() {
                        peek.changed = false;
                    }
                });
            });
            if back {
                peek.changed = false;
            }
        } else {
            lock = theme::dialog(ctx, "Peek", 430.0, |ui| {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                    self.icons.paint(ui.painter(), Icon::Peek, r, 1.0);
                    ui.add_space(8.0);
                    ui.add(
                        Label::new(format!(
                            "\"{name}\" is open in another program, from a private temporary copy.\n\n\
                             When you are done, close that program, then choose Lock. The readable \
                             copy will be deleted. If you saved changes, you will be asked about them."
                        ))
                        .wrap(),
                    );
                });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    reopen = theme::button(ui, "Open again", true).clicked();
                    lock = theme::button(ui, "Lock", true).clicked();
                });
            }) || lock;
        }
        if reopen && let Err(e) = launch(&peek.view.top) {
            self.message("Cannot open file", e.to_string(), true);
        } else if lock {
            self.lock_peek(ctx);
        } else if save && let Some(Peek { mut view, .. }) = self.peek.take() {
            self.start_job(ctx, "Peek", |progress| {
                let result = view.save(progress);
                Finished::Saved(Box::new(view), result)
            });
        } else if discard && let Some(Peek { view, .. }) = self.peek.take() {
            self.close_view(view);
        }
    }

    /// Look for changes; if there are none, the readable copy is deleted.
    pub fn lock_peek(&mut self, ctx: &Context) {
        if let Some(Peek { view, .. }) = self.peek.take() {
            self.start_job(ctx, "Peek", |progress| {
                let result = view.changed(progress);
                Finished::Checked(Box::new(view), result)
            });
        }
    }

    pub fn close_view(&mut self, view: ops::View) {
        match view.close() {
            Ok(()) => self.status = "Locked. The readable copy is gone.".into(),
            Err((view, e)) => {
                self.quitting = false;
                self.peek = Some(Peek { view: *view, changed: false });
                let text = format!(
                    "The readable copy could not be deleted. It is probably still open in another \
                     program. Close that program and choose Lock again.\n\n{e}"
                );
                self.message("Not locked yet", text, true);
            }
        }
    }

    pub(super) fn peek_finished(&mut self, finished: Finished, cancelled: bool) {
        match finished {
            // These two are dealt with before getting here, unless quitting.
            Finished::Items(_) | Finished::Slips(_) => {}
            // Asked to quit while decrypting: dropping the view deletes the copy.
            Finished::Opened(Ok(_)) if self.quitting => {}
            Finished::Opened(Ok(view)) => {
                if let Err(e) = launch(&view.top) {
                    self.message("Cannot open file", e.to_string(), true);
                }
                self.peek = Some(Peek { view: *view, changed: false });
            }
            Finished::Opened(Err(e)) => {
                if !cancelled {
                    self.message("Peek", format!("{e:#}"), true);
                }
            }
            Finished::Checked(view, Ok(false)) | Finished::Saved(view, Ok(())) => self.close_view(*view),
            Finished::Checked(view, Ok(true)) => {
                self.quitting = false;
                self.peek = Some(Peek { view: *view, changed: true });
            }
            Finished::Checked(view, Err(e)) | Finished::Saved(view, Err(e)) => {
                self.quitting = false;
                self.peek = Some(Peek { view: *view, changed: false });
                if !cancelled {
                    self.message("Not locked yet", format!("{e:#}"), true);
                }
            }
        }
    }
}
