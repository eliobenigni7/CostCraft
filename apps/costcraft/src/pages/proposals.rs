//! Changes that an agent or a colleague prepared. Nothing happens until the user approves.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use costcraft_core::*;
use costcraft_io as io;
use egui::{Label, RichText, ScrollArea, Ui};

use crate::app::{Action, Cx};
use crate::files::Ask;
use crate::jobs::Background;
use crate::results::{Stage, View, deliver_to, months, rest_shown};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, bold, col, empty, num, page_title, plural, primary, section, weak, wide,
};

type EffectKey = (Stage, View, usize);

#[derive(Default)]
pub struct Proposals {
    found: Vec<Found>,
    looked: Option<(Option<PathBuf>, Instant)>,
    selected: Option<PathBuf>,
    effect: Background<EffectKey, Result<Effect, String>>,
    /// Counts reads, so that a file that changed is calculated again.
    reads: usize,
}

struct Found {
    path: PathBuf,
    modified: Option<std::time::SystemTime>,
    read: usize,
    content: Result<Arc<io::Proposal>, String>,
    /// Opened by hand: stays although it is not in the folder.
    pinned: bool,
}

/// As shown, and exact.
type Figure = (Decimal, Decimal);

/// What the figures would become.
struct Effect {
    rows: Vec<(String, Figure, Figure)>,
    objects: Vec<CompareRow>,
}

/// Where proposals for a file are looked for.
fn folder(path: &Path) -> PathBuf {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.proposals"))
}

impl Proposals {
    pub fn open(&mut self, path: PathBuf) {
        self.found.retain(|f| f.path != path);
        let found = self.read(path.clone(), true);
        self.found.insert(0, found);
        self.selected = Some(path);
    }

    fn read(&mut self, path: PathBuf, pinned: bool) -> Found {
        self.reads += 1;
        Found {
            modified: std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
            content: io::read_proposal(&path)
                .map(Arc::new)
                .map_err(|e| e.to_string()),
            read: self.reads,
            path,
            pinned,
        }
    }

    /// Looks into the folder again every few seconds: an agent may be writing to it.
    // ponytail: reads small JSON files on the UI thread; move it to a job if folders get large.
    fn look(&mut self, ui: &Ui, file: Option<&Path>) {
        let every = Duration::from_secs(3);
        let file = file.map(Path::to_path_buf);
        if let Some((at, when)) = &self.looked
            && *at == file
            && when.elapsed() < every
        {
            return;
        }
        ui.ctx().request_repaint_after(every);
        self.looked = Some((file.clone(), Instant::now()));
        let mut paths: Vec<PathBuf> = file
            .and_then(|f| std::fs::read_dir(folder(&f)).ok())
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
            .take(200)
            .collect();
        paths.sort();
        self.found.retain(|f| f.pinned || paths.contains(&f.path));
        for path in paths {
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            match self.found.iter().position(|f| f.path == path) {
                Some(i) if self.found[i].modified == modified => {}
                Some(i) => {
                    let pinned = self.found[i].pinned;
                    self.found[i] = self.read(path, pinned);
                }
                None => {
                    let found = self.read(path, false);
                    self.found.push(found);
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.look(ui, cx.path);
        page_title(
            ui,
            "Proposals",
            "Changes prepared by an agent or a colleague. They have no effect until you approve \
             them.",
        );
        ui.horizontal(|ui| {
            if ui.button("Open a proposal…").clicked() {
                cx.act(Action::Ask(Ask::Proposal));
            }
            if let Some(path) = cx.path {
                let text = format!("Looking in {}", folder(path).display());
                ui.add(Label::new(RichText::new(text).color(palette(ui).weak)).truncate());
            }
        });
        if self.found.is_empty() {
            let text = match cx.path {
                None => {
                    "Save this document first. Proposals are read from a folder beside it, or \
                     opened one by one."
                }
                Some(_) => {
                    "An agent connected through the CostCraft command line writes its proposals \
                     into the folder above, and they appear here."
                }
            };
            empty(ui, "No proposals", text);
            return;
        }
        if !self
            .selected
            .as_ref()
            .is_some_and(|p| self.found.iter().any(|f| f.path == *p))
        {
            self.selected = Some(self.found[0].path.clone());
        }
        ui.add_space(6.0);
        Table::new(
            "proposals",
            vec![
                wide("Proposal", 260.0),
                col("From", 160.0),
                col("Changes", 80.0),
                col("Prepared on", 170.0),
            ],
        )
        .max_height(170.0)
        .show(ui, self.found.len(), |row, i| {
            let found = &self.found[i];
            let on = self.selected.as_ref() == Some(&found.path);
            let file = found.path.file_name().unwrap_or_default().to_string_lossy();
            let title = found.content.as_ref().map_or(&*file, |p| p.title.as_str());
            if row.select(on, &format!("Proposal {title}")).clicked() {
                self.selected = Some(found.path.clone());
            }
            row.text(title);
            match &found.content {
                Ok(p) => {
                    row.text(&p.author);
                    row.text(p.commands.len().to_string());
                    row.weak(
                        if !p.model.is_empty() && p.model != cx.model().settings.name {
                            format!("another document, {}", p.model)
                        } else if p.revision == cx.doc.revision() {
                            "this revision".to_string()
                        } else {
                            format!("revision {}, now {}", p.revision, cx.doc.revision())
                        },
                    );
                }
                Err(_) => {
                    row.weak("cannot be read");
                }
            }
        });
        let Some(at) = self
            .found
            .iter()
            .position(|f| Some(&f.path) == self.selected.as_ref())
        else {
            return;
        };
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.details(ui, cx, at));
    }

    fn details(&mut self, ui: &mut Ui, cx: &mut Cx, at: usize) {
        let p = palette(ui);
        let found = &self.found[at];
        let read = found.read;
        let file = found.path.clone();
        let proposal = match &found.content {
            Ok(proposal) => proposal.clone(),
            Err(problem) => {
                ui.add_space(theme::SECTION);
                ui.colored_label(p.error, problem);
                if ui.button("Dismiss").clicked() {
                    self.dismiss(cx, &file);
                }
                return;
            }
        };
        ui.add_space(theme::SECTION);
        ui.label(RichText::new(&proposal.title).font(theme::display(19.0)));
        weak(ui, format!("Prepared by {}", proposal.author));
        ui.scope(|ui| {
            ui.set_max_width(720.0);
            ui.add_space(4.0);
            ui.add(Label::new(&proposal.reason).wrap());
            for (title, list) in [
                ("Evidence", &proposal.evidence),
                ("Not settled", &proposal.unsure),
            ] {
                if list.is_empty() {
                    continue;
                }
                section(ui, title);
                for line in list {
                    ui.add(Label::new(line).wrap());
                }
            }
        });
        let doubt = proposal.doubt(cx.doc);
        section(
            ui,
            &format!(
                "It would make {}",
                plural(proposal.commands.len(), "change", "changes")
            ),
        );
        for command in proposal.commands.iter().take(60) {
            ui.add(Label::new(command.describe()).truncate());
        }
        if proposal.commands.len() > 60 {
            weak(ui, format!("and {} more", proposal.commands.len() - 60));
        }

        section(ui, &format!("Effect on {}", cx.view.period_label()));
        let view = View {
            scenario: None,
            ..cx.view.clone()
        };
        let key: EffectKey = (cx.stage, view.clone(), read);
        let doc_state = cx.doc.state();
        self.effect.request(ui.ctx(), &key, || {
            let (state, proposal) = (doc_state.clone(), proposal.clone());
            let (author, revision) = (cx.author.to_string(), cx.doc.revision());
            move || effect(state, &proposal, &view, &author, revision)
        });
        let current = self.effect.is_current(&key);
        let mut fits = false;
        match self.effect.latest().filter(|_| current) {
            None if self.effect.has_failed(&key) => {
                weak(ui, "CostCraft met an internal error while calculating it.");
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    weak(ui, "Calculating before and after…");
                });
            }
            Some(Err(problem)) => {
                ui.colored_label(p.error, "These changes cannot be applied:");
                ui.colored_label(p.error, problem);
            }
            Some(Ok(effect)) => {
                fits = true;
                show_effect(ui, effect, cx.model().settings.decimals);
            }
        }

        ui.add_space(14.0);
        if let Some(doubt) = &doubt {
            let words = format!(
                "Be careful: {doubt}. The effect above is on this document as it is now; read \
                 the changes again before you approve them."
            );
            ui.add(Label::new(words).wrap());
            ui.add_space(4.0);
        }
        if cx.view.scenario.is_some() {
            weak(
                ui,
                "Approving changes the file itself, not the active scenario.",
            );
        }
        let mut dismiss = false;
        ui.horizontal(|ui| {
            let text = if doubt.is_some() {
                "Approve anyway"
            } else {
                "Approve"
            };
            if primary(ui, fits, text).clicked() {
                cx.act(Action::Approve {
                    commands: proposal.commands.clone(),
                    author: proposal.author.clone(),
                    revision: cx.doc.revision(),
                    file: file.clone(),
                });
            }
            dismiss |= ui
                .button("Dismiss")
                .on_hover_text("Moves the file into the folder “done”")
                .clicked();
        });
        ui.add_space(20.0);
        if dismiss {
            self.dismiss(cx, &file);
        }
    }

    fn dismiss(&mut self, cx: &mut Cx, file: &Path) {
        if let Err(problem) = self.put_away(cx.path, file) {
            cx.act(Action::Refuse(problem));
        }
    }

    /// Takes a proposal off the list. Its file stays on disk, out of the way, for whoever wants
    /// to look back.
    pub fn put_away(&mut self, document: Option<&Path>, file: &Path) -> Result<(), String> {
        self.found.retain(|f| f.path != file);
        self.selected = None;
        if document.is_none_or(|p| file.parent() != Some(&folder(p))) {
            return Ok(());
        }
        let done = file.with_file_name("done");
        let to = done.join(file.file_name().unwrap_or_default());
        std::fs::create_dir_all(&done)
            .and_then(|()| {
                if to.exists() {
                    return Err(std::io::Error::other("the folder already has that file"));
                }
                std::fs::rename(file, &to)
            })
            .map_err(|error| {
                let (file, done) = (file.display(), done.display());
                format!("{file} could not be moved to {done}: {error}")
            })
    }
}

fn effect(
    state: State,
    proposal: &io::Proposal,
    view: &View,
    author: &str,
    revision: u64,
) -> Result<Effect, String> {
    let figures = |state: &State| -> Result<Vec<Run>, String> {
        months(state, view)
            .into_iter()
            .map(|period| {
                let key = RunKey {
                    version: view.version.clone(),
                    period,
                    scenario: None,
                };
                run(state, &key).map_err(|e| e.to_string())
            })
            .collect()
    };
    let before = figures(&state)?;
    let mut doc = Document::restore(state, vec![], revision).map_err(|e| e.to_string())?;
    doc.apply(proposal.commands.clone(), author, "", None)
        .map_err(|e| e.to_string())?;
    let after = figures(doc.state())?;
    let (a, b): (Vec<&Run>, Vec<&Run>) = (before.iter().collect(), after.iter().collect());
    // Rounded as in the top bar and on the Unallocated page.
    let stopped = |runs: &[&Run]| -> Vec<Figure> {
        let decimals = runs.last().map_or(2, |r| r.model.settings.decimals);
        let by_reason = Reason::ALL.map(|reason| {
            let all = runs.iter().flat_map(|r| &r.unallocated);
            all.filter(|u| u.reason == reason).map(|u| u.amount).sum()
        });
        let (total, sum) = (ledger_total(runs), by_reason.iter().copied().sum());
        let shown = rest_shown(total, &[total - sum], decimals);
        let parts = deliver_to(shown, &by_reason, decimals);
        let mut figures = vec![(total.round(decimals), total), (shown, sum)];
        figures.extend(parts.into_iter().zip(by_reason));
        figures
    };
    let names = ["Ledger total".to_string(), "Unallocated".to_string()];
    let reasons = Reason::ALL.map(|r| format!("Unallocated: {}", r.label()));
    let rows = names
        .into_iter()
        .chain(reasons)
        .zip(stopped(&a).into_iter().zip(stopped(&b)))
        .enumerate()
        // Cost can stop for another reason while the total stays the same.
        .filter(|(i, (_, (a, b)))| *i < 2 || a.1 != b.1)
        .map(|(_, (name, (a, b)))| (name, a, b))
        .collect();
    let mut objects: Vec<CompareRow> = compare(&a, &b)
        .into_iter()
        .filter(|r| r.object.is_some() && !r.delta().is_zero())
        .collect();
    objects.sort_by_key(|r| std::cmp::Reverse(r.delta().abs()));
    objects.truncate(12);
    Ok(Effect { rows, objects })
}

fn show_effect(ui: &mut Ui, effect: &Effect, decimals: u8) {
    let objects = effect.objects.len();
    let largest = effect
        .objects
        .iter()
        .map(|r| r.delta().abs())
        .max()
        .unwrap_or(Decimal::ZERO);
    if objects == 0 && effect.rows.iter().all(|(_, a, b)| a.1 == b.1) {
        ui.label(
            "Nothing changes in this selection: neither a figure nor why cost is unallocated.",
        );
        return;
    }
    Table::new(
        "effect",
        vec![
            wide("", 220.0),
            num("Before", 130.0),
            num("After", 130.0),
            num("Change", 130.0),
            wide("", 90.0),
        ],
    )
    .max_height(f32::INFINITY)
    .show(ui, effect.rows.len() + objects, |row, i| {
        let (name, a, b) = match effect.rows.get(i) {
            Some((name, a, b)) => {
                row.text(bold(name));
                (None, *a, *b)
            }
            None => {
                let r = &effect.objects[i - effect.rows.len()];
                row.text(&r.name);
                let figure = |value: Decimal| (value.round(decimals), value);
                (Some(()), figure(r.a), figure(r.b))
            }
        };
        let look = Look::plain(decimals);
        let ((from, a), (to, b)) = (a, b);
        row.money(look, from, a);
        row.money(look, to, b);
        row.money(look.signed(), to - from, b - a);
        if name.is_some() {
            row.change_bar(b - a, largest);
        }
    });
}
