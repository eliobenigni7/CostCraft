//! File dialogs, preferences and the copies that survive a crash.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// What a file is wanted for.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Open,
    SaveAs,
    ExportXlsx,
    ExportCsv,
    /// These reports, read for what the top bar selects.
    Deliver(Format, Vec<costcraft_core::Report>),
    SaveTemplate,
    OpenTemplate,
    Proposal,
    Source,
}

/// How reports are delivered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Html,
    Xlsx,
    /// One report only.
    Csv,
}

/// Where paths come from. Tests answer the dialogs themselves.
pub enum Dialogs {
    System,
    /// Answers in order; then every dialog is cancelled.
    Scripted(Vec<PathBuf>),
}

impl Dialogs {
    pub fn ask(&mut self, ctx: &egui::Context, ask: &Ask, name: &str) -> Receiver<Option<PathBuf>> {
        if let Dialogs::Scripted(answers) = self {
            let (send, receive) = channel();
            let answer = (!answers.is_empty()).then(|| answers.remove(0));
            let _ = send.send(answer);
            return receive;
        }
        let dialog = rfd::FileDialog::new();
        let name = match ask {
            Ask::Deliver(_, reports) => match reports.as_slice() {
                [only] => only
                    .name
                    .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-"),
                _ => format!("{name} reports"),
            },
            _ => name.to_string(),
        };
        let ask = ask.clone();
        let work = move || match ask {
            Ask::Open => dialog
                .add_filter("CostCraft file", &["costcraft"])
                .pick_file(),
            Ask::SaveAs => dialog
                .add_filter("CostCraft file", &["costcraft"])
                .set_file_name(format!("{name}.costcraft"))
                .save_file(),
            Ask::ExportXlsx => dialog
                .add_filter("Excel workbook", &["xlsx"])
                .set_file_name(format!("{name}.xlsx"))
                .save_file(),
            Ask::ExportCsv => dialog
                .set_title("Choose a new or empty folder for the CSV files")
                .pick_folder(),
            Ask::Deliver(format, _) => {
                let (kind, extension) = match format {
                    Format::Html => ("Web page", "html"),
                    Format::Xlsx => ("Excel workbook", "xlsx"),
                    Format::Csv => ("CSV file", "csv"),
                };
                dialog
                    .add_filter(kind, &[extension])
                    .set_file_name(format!("{name}.{extension}"))
                    .save_file()
            }
            Ask::SaveTemplate => dialog
                .add_filter("CostCraft template", &["json"])
                .set_file_name(format!("{name}.template.json"))
                .save_file(),
            Ask::OpenTemplate => dialog
                .add_filter("CostCraft template", &["json"])
                .pick_file(),
            Ask::Proposal => dialog.add_filter("Proposal", &["json"]).pick_file(),
            Ask::Source => dialog
                .add_filter("Tables", &["csv", "txt", "tsv", "xlsx", "xls", "xlsb"])
                .add_filter("All files", &["*"])
                .pick_file(),
        };
        if cfg!(target_os = "macos") {
            // Cocoa only shows dialogs from the main thread.
            let (send, receive) = channel();
            let _ = send.send(work());
            receive
        } else {
            crate::jobs::spawn(ctx, work)
        }
    }
}

/// The folder for this computer's own data.
pub fn data_dir() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or(var("HOME").map(|h| h.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("CostCraft")
}

pub fn user_name() -> String {
    ["USERNAME", "USER"]
        .iter()
        .find_map(|v| std::env::var(v).ok())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Unknown user".into())
}

const RECENT: usize = 8;

/// Appearance and recent files, one `key=value` per line.
pub struct Preferences {
    file: PathBuf,
    pub theme: egui::ThemePreference,
    pub recent: Vec<PathBuf>,
}

impl Preferences {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join("preferences.txt");
        let mut out = Self {
            theme: egui::ThemePreference::System,
            recent: vec![],
            file,
        };
        for line in fs::read_to_string(&out.file).unwrap_or_default().lines() {
            match line.split_once('=') {
                Some(("theme", "light")) => out.theme = egui::ThemePreference::Light,
                Some(("theme", "dark")) => out.theme = egui::ThemePreference::Dark,
                Some(("recent", path)) => out.recent.push(path.into()),
                _ => {}
            }
        }
        out.recent.truncate(RECENT);
        out
    }

    pub fn opened(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.into());
        self.recent.truncate(RECENT);
        self.save();
    }

    /// Preferences are a convenience: failing to keep them must not get in the way.
    pub fn save(&self) {
        let theme = match self.theme {
            egui::ThemePreference::Light => "light",
            egui::ThemePreference::Dark => "dark",
            egui::ThemePreference::System => "system",
        };
        let mut text = format!("theme={theme}\n");
        for path in &self.recent {
            text.push_str(&format!("recent={}\n", path.display()));
        }
        if let Some(folder) = self.file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let _ = fs::write(&self.file, text);
    }
}

/// Unsaved work left behind by a window that did not close properly.
#[derive(Clone, Debug, PartialEq)]
pub struct Leftover {
    pub copy: PathBuf,
    /// The file it belongs to, if it was ever saved.
    pub original: Option<PathBuf>,
}

/// This window's place for recovery copies. The lock tells other windows that it is in use.
pub struct Recovery {
    folder: PathBuf,
    name: String,
    _lock: Option<File>,
}

impl Recovery {
    pub fn new(data: &Path) -> Self {
        let folder = data.join("recovery");
        let _ = fs::create_dir_all(&folder);
        for n in 1..100 {
            let name = format!("window-{n}");
            let copy = folder.join(format!("{name}.costcraft"));
            let lock = File::create(folder.join(format!("{name}.lock"))).ok();
            let mine = lock.as_ref().is_some_and(|l| l.try_lock().is_ok());
            if mine && !copy.exists() {
                return Self {
                    folder,
                    name,
                    _lock: lock,
                };
            }
        }
        Self {
            folder,
            name: format!("window-{}", std::process::id()),
            _lock: None,
        }
    }

    pub fn copy(&self) -> PathBuf {
        self.folder.join(format!("{}.costcraft", self.name))
    }

    /// Notes which file the copy belongs to.
    pub fn note(&self, original: Option<&Path>) {
        let text = original.map_or(String::new(), |p| p.display().to_string());
        let _ = fs::write(self.copy().with_extension("origin"), text);
    }

    /// Makes the copy of a window that is gone this window's own, so that restored work is never
    /// without one.
    pub fn adopt(&self, copy: &Path, original: Option<&Path>) -> bool {
        let moved = fs::rename(copy, self.copy()).is_ok();
        if moved {
            self.note(original);
            remove_copy(copy);
        }
        moved
    }

    pub fn remove(&self) {
        remove_copy(&self.copy());
    }

    /// Copies whose window is gone.
    pub fn leftovers(&self) -> Vec<Leftover> {
        let mut out: Vec<Leftover> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "costcraft") && *p != self.copy())
            .filter(|p| File::open(p.with_extension("lock")).map_or(true, |l| l.try_lock().is_ok()))
            .map(|copy| {
                let original = fs::read_to_string(copy.with_extension("origin"))
                    .ok()
                    .filter(|t| !t.is_empty())
                    .map(PathBuf::from);
                Leftover { copy, original }
            })
            .collect();
        out.sort_by(|a, b| a.copy.cmp(&b.copy));
        out
    }
}

pub fn remove_copy(copy: &Path) {
    let _ = fs::remove_file(copy);
    let _ = fs::remove_file(copy.with_extension("origin"));
}
