//! The Compress and Split window.

use super::*;
use crate::ops::{Cut, PackOptions, Style};

/// Sizes by purpose. Email attachments grow by about 37% in transit (base64 with
/// line breaks), so the pieces are smaller than the mail provider's stated limit.
const SIZES: [(&str, Option<u64>); 7] = [
    ("One file, not cut up", None),
    ("Email, 25 MB limit (18 MB pieces)", Some(18_000_000)),
    ("Email, 10 MB limit (7 MB pieces)", Some(7_000_000)),
    ("100 MB", Some(100_000_000)),
    ("1 GB", Some(1_000_000_000)),
    ("USB stick, FAT32 (4 GB limit)", Some(4_000_000_000)),
    ("Other size...", None),
];
const EMAIL: [usize; 2] = [1, 2];
const OTHER: usize = SIZES.len() - 1;

pub struct PackDialog {
    /// Cutting up an existing file, rather than compressing.
    pub split: bool,
    paths: Vec<PathBuf>,
    name: String,
    size: usize,
    other: String,
    style: Style,
    protect: bool,
    password: Zeroizing<String>,
    again: Zeroizing<String>,
    show: bool,
    delete: bool,
    error: String,
    fresh: bool,
    focus_password: bool,
    pub cancel_focused: bool,
    /// Size of the selection, worked out in the background.
    bytes: Option<u64>,
    measuring: mpsc::Receiver<Option<u64>>,
}

impl PackDialog {
    pub fn new(ctx: &Context, paths: Vec<PathBuf>, split: bool) -> Self {
        let name = match paths.as_slice() {
            [one] if one.is_dir() => one.file_name(),
            [one] => one.file_stem(),
            _ => None,
        };
        let name = name.map_or("Archive".into(), |n| n.to_string_lossy().into_owned());
        let (tx, measuring) = mpsc::channel();
        let (sources, ctx) = (paths.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(ops::measure(&sources));
            ctx.request_repaint();
        });
        Self {
            split,
            paths,
            name,
            size: usize::from(split),
            other: "50".into(),
            style: if split { Style::Numbered } else { Style::Separate },
            protect: false,
            password: Zeroizing::new(String::with_capacity(256)),
            again: Zeroizing::new(String::with_capacity(256)),
            show: false,
            delete: false,
            error: String::new(),
            fresh: true,
            focus_password: false,
            cancel_focused: false,
            bytes: None,
            measuring,
        }
    }

    #[cfg(test)]
    pub fn typed(&self) -> &str {
        &self.password
    }

    #[cfg(test)]
    pub fn choose_other(&mut self, mb: &str) {
        (self.size, self.other) = (OTHER, mb.into());
    }

    /// The new password, if the user should be shown it before the originals go.
    pub fn unseen_password(&self) -> Option<&str> {
        (self.protect && self.delete && !self.show).then_some(self.password.as_str())
    }

    pub fn title(&self) -> &'static str {
        if self.split { "Split" } else { "Compress" }
    }

    fn piece(&self) -> Result<Option<u64>, String> {
        if self.size != OTHER {
            return Ok(SIZES[self.size].1);
        }
        let mb: f64 = self.other.trim().replace(',', ".").parse().unwrap_or(0.0);
        let bytes = (mb * 1_000_000.0) as u64;
        if !mb.is_finite() || bytes < ops::MIN_PIECE.max(100_000) {
            return Err("Please type a piece size in MB, at least 0.1.".into());
        }
        Ok(Some(bytes))
    }

    /// The chosen style, corrected for combinations that make no sense.
    fn style(&self) -> Style {
        let no_separate = self.protect || self.split || self.size == 0;
        if self.style == Style::Separate && no_separate { Style::Numbered } else { self.style }
    }

    pub fn check(&self) -> Result<(), String> {
        let piece = self.piece()?;
        if self.split {
            if piece.is_none() {
                return Err("Please choose a piece size.".into());
            }
            return Ok(());
        }
        ops::check_name(&self.name).map_err(|e| e.to_string())?;
        if self.protect && self.password.is_empty() {
            return Err("Please type a password.".into());
        }
        if self.protect && self.password != self.again {
            return Err("The two passwords are not the same.".into());
        }
        Ok(())
    }

    pub fn set_error(&mut self, error: String) {
        self.error = error;
    }

    /// Hand over to the worker thread. Also says whether readable originals remain
    /// next to a protected copy, which deserves a reminder.
    pub fn into_work(self) -> (impl FnOnce(&Progress) -> Vec<Outcome> + Send + 'static, bool) {
        let piece = self.piece().unwrap_or(None);
        let style = self.style();
        let options = PackOptions {
            name: self.name.trim().to_owned(),
            piece,
            style,
            password: self.protect.then(|| SecretString::from(self.password.as_str().to_owned())),
            delete: self.delete,
        };
        let (paths, split) = (self.paths, self.split);
        let reminder = self.protect && !self.delete;
        let work = move |progress: &Progress| {
            let source = paths[0].clone();
            let result = if split {
                let cut = if style == Style::Rasher { Cut::Rasher } else { Cut::Numbered };
                ops::split_file(&source, piece.unwrap_or(u64::MAX), cut, options.delete, progress)
            } else {
                ops::pack(&paths, &options, progress)
            };
            vec![Outcome { source, result }]
        };
        (work, reminder)
    }

    fn estimate(&self) -> Option<String> {
        let piece = self.piece().ok()??;
        let count = self.bytes?.div_ceil(piece).max(1);
        let about = if self.split { "" } else { "roughly " };
        let mut text = format!("This makes {about}{count} piece(s).");
        if EMAIL.contains(&self.size) && count > 10 {
            text += " That is a lot of email. A sharing link may be easier.";
        }
        Some(text)
    }

    pub fn form(&mut self, ui: &mut Ui, ok: &mut bool, cancel: &mut bool) {
        if let Ok(bytes) = self.measuring.try_recv() {
            self.bytes = bytes;
        }
        let what = match self.paths.as_slice() {
            [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            many => format!("{} items", many.len()),
        };
        ui.add(Label::new(format!("{}: {what}", self.title())).truncate());
        ui.add_space(8.0);
        egui::Grid::new("pack").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            if !self.split {
                let label = ui.label("Name:");
                let id = Id::unique("pack name");
                let r = theme::text_field(ui, &mut self.name, id, 290.0, false).labelled_by(label.id);
                if std::mem::take(&mut self.fresh) {
                    r.request_focus();
                }
                ui.end_row();
            }
            let label = ui.label("Piece size:");
            ui.horizontal(|ui| {
                let sizes = usize::from(self.split)..SIZES.len();
                theme::well(ui, Color32::WHITE, |ui| {
                    let v = ui.visuals_mut();
                    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.open, &mut v.widgets.active] {
                        w.weak_bg_fill = Color32::WHITE;
                        w.bg_stroke = Stroke::NONE;
                        w.fg_stroke.color = Color32::BLACK;
                    }
                    egui::ComboBox::from_id_salt("piece size")
                        .width(286.0)
                        .selected_text(SIZES[self.size].0)
                        .show_ui(ui, |ui| {
                            let v = ui.visuals_mut();
                            v.widgets.hovered.weak_bg_fill = theme::NAVY;
                            v.widgets.hovered.fg_stroke.color = Color32::WHITE;
                            for i in sizes {
                                ui.selectable_value(&mut self.size, i, SIZES[i].0);
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
            });
            ui.end_row();
            if self.size == OTHER {
                let label = ui.label("Size in MB:");
                theme::text_field(ui, &mut self.other, Id::unique("other size"), 90.0, false)
                    .labelled_by(label.id);
                ui.end_row();
            }
        });
        if let Some(text) = self.estimate() {
            ui.add_space(2.0);
            ui.add(Label::new(text).wrap());
        }

        ui.add_space(8.0);
        let mut style = self.style();
        let pieces = self.size != 0;
        theme::black_text(ui, |ui| {
            if pieces && !self.split {
                ui.add_enabled_ui(!self.protect, |ui| {
                    ui.radio_value(&mut style, Style::Separate, "Separate zips: each one opens on its own");
                });
            }
            let numbered = match (pieces, self.protect) {
                (true, _) => "Numbered pieces: can also be joined without Rasher Crypt",
                (false, false) => "Ordinary zip file: opens anywhere",
                (false, true) => "Encrypted file: also opens with the free \"age\" tool",
            };
            ui.radio_value(&mut style, Style::Numbered, numbered);
            ui.radio_value(&mut style, Style::Rasher, "Rasher Crypt format: needs Rasher Crypt to open");
        });
        // Only store a real change, so that ticking the password box and unticking it
        // again brings back the earlier choice.
        if style != self.style() {
            self.style = style;
        }
        if style == Style::Rasher && !self.protect && !self.split {
            ui.add(Label::new("This does not protect the contents. Only a password does.").wrap());
        }

        ui.add_space(6.0);
        if !self.split {
            if theme::checkbox(ui, &mut self.protect, "Protect with a password").changed() {
                self.focus_password = self.protect;
            }
            if self.protect {
                let [first, second] = password_ids();
                egui::Grid::new("passwords").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                    for (label, text, id) in [
                        ("Password:", &mut self.password, first),
                        ("Type it again:", &mut self.again, second),
                    ] {
                        let label = ui.label(label);
                        let r = theme::text_field(ui, text, id, 260.0, !self.show).labelled_by(label.id);
                        if self.focus_password && id == first {
                            // New widgets cannot take the focus right away, so ask until it works.
                            self.focus_password = !r.has_focus();
                            r.request_focus();
                        }
                        ui.end_row();
                    }
                });
                caps_warning(ui);
                theme::checkbox(ui, &mut self.show, "Show password");
                ui.add(Label::new("A forgotten password cannot be recovered. Never send it along with the files.").wrap());
            }
        }
        theme::checkbox(ui, &mut self.delete, "Delete the original after checking the new copy");
        if !self.error.is_empty() {
            ui.add_space(4.0);
            ui.colored_label(theme::ERROR, &self.error);
        }
        ui.add_space(10.0);
        ok_cancel(ui, ok, cancel, &mut self.cancel_focused);
    }
}
