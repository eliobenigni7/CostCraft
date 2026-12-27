//! What was imported, and every ledger line with the place it went to.

use std::sync::Arc;

use costcraft_core::*;
use egui::{RichText, ScrollArea, Ui};

use crate::app::{Action, Cx};
use crate::import::Kind;
use crate::jobs::Background;
use crate::results::{Destination, Results, Stage, View};
use crate::theme;
use crate::widgets::{
    Look, Table, bold, col, count, dialog, empty, exact_money, grouped, num, page_title, plural,
    primary, search, section, weak, wide,
};

type ListKey = ((Stage, View), Option<Id>, String);

#[derive(Default)]
pub struct Ledger {
    selected: Option<Id>,
    filter: String,
    lines: Background<ListKey, Listed>,
    totals: Background<Stage, Vec<String>>,
    rejected: Option<Id>,
}

/// The lines that match, as positions in the runs, and their cost as delivered.
struct Listed {
    at: Vec<(u32, u32, u32)>,
    shown: Vec<Decimal>,
    total: Decimal,
    exact: Decimal,
    dimensions: Vec<(Id, String)>,
}

impl Ledger {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let batches = cx.doc.state().batches.clone();
        page_title(
            ui,
            "Ledger",
            "Every recorded cost as it arrived. Lines are never split or altered; imports are \
             added, removed or replaced whole.",
        );
        ui.horizontal_wrapped(|ui| {
            if primary(ui, true, "Import a ledger…").clicked() {
                cx.act(Action::Import(Kind::Ledger));
            }
            for (kind, text) in [
                (Kind::Metrics, "Import metrics…"),
                (Kind::Objects, "Import cost objects…"),
                (Kind::Taxonomy, "Import a taxonomy…"),
            ] {
                if ui.button(text).clicked() {
                    cx.act(Action::Import(kind));
                }
            }
        });
        if batches.is_empty() {
            empty(
                ui,
                "No ledger lines yet",
                "Start with a ledger export: a CSV file or an Excel workbook with one cost in \
                 each row. CostCraft shows how it reads the file and asks before it imports.",
            );
            return;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !batches.iter().any(|b| b.id == *id))
        {
            self.selected = None;
        }
        ui.add_space(4.0);
        self.imports(ui, cx, &batches);
        self.browse(ui, cx, &batches);
        self.rejects(ui, &batches);
    }

    fn imports(&mut self, ui: &mut Ui, cx: &mut Cx, batches: &[Arc<Batch>]) {
        self.totals.request(ui.ctx(), &cx.stage, || {
            let batches = batches.to_vec();
            let decimals = cx.model().settings.decimals;
            move || batches.iter().map(|b| total_words(b, decimals)).collect()
        });
        let current = self.totals.is_current(&cx.stage);
        let totals = self.totals.latest().filter(|_| current);
        let state = cx.doc.state();
        let versions = &state.versions;
        // Newest first: the last import is what one looks for.
        let order: Vec<usize> = (0..batches.len()).rev().collect();
        let mut act = None;
        Table::new(
            "imports",
            vec![
                col("Version", 84.0),
                col("Period", 66.0),
                col("Source", 104.0),
                wide("File", 100.0),
                num("Lines", 56.0),
                num("Left out", 62.0),
                num("Total", 222.0),
                col("Imported", 104.0),
                col("", 70.0),
            ],
        )
        .max_height((ui.available_height() * 0.3).max(96.0))
        .show(ui, order.len(), |row, i| {
            let batch = &batches[order[i]];
            let on = self.selected.as_ref() == Some(&batch.id);
            let name = format!("Import {} of {}", batch.file_name, batch.period);
            if row.select(on, &name).clicked() {
                self.selected = (!on).then(|| batch.id.clone());
                let in_view = batch.version == cx.view.version
                    && cx.view.from <= batch.period
                    && batch.period <= cx.view.to;
                if !on && !in_view {
                    act = Some(Action::Look(View {
                        version: batch.version.clone(),
                        from: batch.period,
                        to: batch.period,
                        scenario: None,
                    }));
                }
            }
            let version = versions.iter().find(|v| v.id == batch.version);
            row.text(version.map_or(batch.version.as_str(), |v| &v.name));
            row.text(batch.period.to_string());
            row.text(&batch.source);
            row.text(&batch.file_name);
            row.text(count(batch.lines.len()));
            if batch.rejected.is_empty() {
                row.weak("–");
            } else if row.link(
                &batch.rejected.len().to_string(),
                &format!("Rows left out of {}", batch.file_name),
            ) {
                self.rejected = Some(batch.id.clone());
            }
            row.text(totals.and_then(|t| t.get(order[i])).map_or("…", |t| t));
            row.weak(format!("{}, {}", day(&batch.imported_at), batch.author));
            let closed = state.is_closed(&batch.version, batch.period);
            if closed {
                row.weak("closed");
            } else if row.link("Remove", &format!("Remove {name}")) {
                act = Some(Action::ApplyToDocument(vec![Command::RemoveBatch {
                    id: batch.id.clone(),
                }]));
            }
        });
        if let Some(action) = act {
            cx.act(action);
        }
    }

    fn browse(&mut self, ui: &mut Ui, cx: &mut Cx, batches: &[Arc<Batch>]) {
        let Some(results) = cx.results.cloned() else {
            return;
        };
        let title = match self
            .selected
            .as_ref()
            .and_then(|id| batches.iter().find(|b| b.id == *id))
        {
            Some(batch) => format!("Lines of {}, {}", batch.file_name, batch.period),
            None => format!("Lines of {}", cx.view.period_label()),
        };
        section(ui, &title);
        let key: ListKey = (
            results.key.clone(),
            self.selected.clone(),
            self.filter.clone(),
        );
        self.lines.request(ui.ctx(), &key, || {
            let (results, key) = (results.clone(), key.clone());
            move || list(&results, key.1.as_ref(), &key.2)
        });
        let known = self
            .lines
            .latest()
            .filter(|_| self.lines.is_current(&key) || self.same_figures(&key));
        ui.horizontal(|ui| {
            search(
                ui,
                "Filter by any value or cost object",
                &mut self.filter,
                280.0,
            );
            match known {
                Some(l) => weak(ui, plural(l.at.len(), "line", "lines")),
                None => weak(ui, "Looking…"),
            };
            if self.selected.is_some() && ui.button("Show all imports").clicked() {
                self.selected = None;
            }
        });
        let Some(listed) = known else { return };
        let decimals = results.decimals();
        let mut columns = vec![num("Row", 54.0)];
        columns.extend(
            listed
                .dimensions
                .iter()
                .map(|(_, name)| wide(name.clone(), 82.0)),
        );
        columns.push(num("As recorded", 114.0));
        columns.push(num(
            format!("Cost, {}", results.model.settings.currency),
            102.0,
        ));
        columns.push(wide("Went to", 110.0));
        let mut traced = None;
        Table::new("lines", columns)
            .with_total()
            .show(ui, listed.at.len(), |row, i| {
                let Some((r, b, l)) = listed.at.get(i) else {
                    row.text(bold("Total"));
                    for _ in 0..listed.dimensions.len() + 1 {
                        row.skip();
                    }
                    let look = Look::plain(decimals).strong(true);
                    row.money(look, listed.total, listed.exact);
                    return;
                };
                let (r, b, l) = (*r as usize, *b as usize, *l as usize);
                let batch = &results.runs[r].batches[b];
                let lines = &batch.batch.lines;
                row.weak(lines.rows[l].to_string());
                for (id, _) in &listed.dimensions {
                    row.text(lines.dimension(id, l));
                }
                row.weak(format!(
                    "{} {}",
                    exact_money(lines.amounts[l]),
                    lines.currencies.get(l)
                ));
                row.money(Look::plain(decimals), listed.shown[i], batch.amount(l));
                match results.destination(r, b, l) {
                    Destination::Object(name) => {
                        if row.link(name, &format!("Trace {name}")) {
                            traced = object_at(&results.runs[r], batch.cells[l]);
                        }
                    }
                    Destination::Stopped(reason) => {
                        let color = row.palette().stopped;
                        row.text(RichText::new(reason.label()).color(color));
                    }
                }
            });
        if let Some(id) = traced {
            cx.trace(TraceTarget::Object(id));
        }
    }

    /// While only the filter changes, the previous list stays on screen.
    fn same_figures(&self, key: &ListKey) -> bool {
        self.lines.latest_key().is_some_and(|k| k.0 == key.0)
    }

    fn rejects(&mut self, ui: &mut Ui, batches: &[Arc<Batch>]) {
        let Some(batch) = self
            .rejected
            .as_ref()
            .and_then(|id| batches.iter().find(|b| b.id == *id))
        else {
            return;
        };
        let response = dialog(ui, "rejects").show(ui.ctx(), |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new("Rows left out").font(theme::display(18.0)));
            weak(
                ui,
                format!(
                    "These rows of {} could not be read and are not in the ledger total.",
                    batch.file_name
                ),
            );
            ui.add_space(6.0);
            ScrollArea::vertical().max_height(320.0).show_rows(
                ui,
                20.0,
                batch.rejected.len(),
                |ui, range| {
                    for reject in &batch.rejected[range] {
                        ui.label(format!("Row {}: {}", reject.row, reject.reason));
                    }
                },
            );
            ui.add_space(8.0);
            ui.button("Close").clicked()
        });
        if response.inner || response.should_close() {
            self.rejected = None;
        }
    }
}

fn object_at(run: &Run, cell: u32) -> Option<Id> {
    match run.cells[cell as usize].place {
        Place::Object(o) => Some(run.objects[o as usize].id.clone()),
        Place::Ledger => None,
    }
}

/// The date of a timestamp.
pub fn day(at: &str) -> &str {
    at.split('T').next().unwrap_or(at)
}

fn total_words(batch: &Batch, decimals: u8) -> String {
    let codes = batch.lines.currencies.codes();
    let names = batch.lines.currencies.values();
    let mut sums = vec![Decimal::ZERO; names.len()];
    for (code, amount) in codes.iter().zip(&batch.lines.amounts) {
        sums[*code as usize] += *amount;
    }
    let words: Vec<String> = names
        .iter()
        .zip(sums)
        .filter(|(name, sum)| !name.is_empty() || !sum.is_zero())
        .map(|(name, sum)| format!("{} {name}", grouped(sum, decimals)))
        .collect();
    words.join(", ")
}

fn list(results: &Results, only: Option<&Id>, filter: &str) -> Listed {
    let wanted = fold(filter);
    let mut at = Vec::new();
    let mut amounts = Vec::new();
    let mut seen: std::collections::BTreeSet<&str> = Default::default();
    for (r, run) in results.runs.iter().enumerate() {
        // Decided once per distinct value or place, not once per line.
        let cell_hits: Vec<bool> = run
            .cells
            .iter()
            .enumerate()
            .map(|(c, cell)| match cell.place {
                Place::Object(o) => fold(run.object_name(o)).contains(&wanted),
                Place::Ledger => results.stops[r]
                    .get(&(c as u32))
                    .is_some_and(|i| fold(run.unallocated[*i].reason.label()).contains(&wanted)),
            })
            .collect();
        for (b, batch) in run.batches.iter().enumerate() {
            if only.is_some_and(|id| *id != batch.batch.id) {
                continue;
            }
            let lines = &batch.batch.lines;
            let columns: Vec<(&Column, Vec<bool>)> = lines
                .dimensions
                .values()
                .map(|c| {
                    let hits = c.values().iter().map(|v| fold(v).contains(&wanted));
                    (c, hits.collect())
                })
                .collect();
            for (id, column) in &lines.dimensions {
                if column.values().len() > 1 {
                    seen.insert(id);
                }
            }
            for l in 0..lines.len() {
                let hit = wanted.is_empty()
                    || cell_hits[batch.cells[l] as usize]
                    || columns.iter().any(|(c, ok)| ok[c.codes()[l] as usize]);
                if hit {
                    at.push((r as u32, b as u32, l as u32));
                    amounts.push(batch.amount(l));
                }
            }
        }
    }
    let (total, shown) = deliver(&amounts, results.decimals());
    Listed {
        at,
        shown,
        total,
        exact: amounts.iter().copied().sum(),
        dimensions: results
            .model
            .dimensions
            .iter()
            .filter(|d| seen.contains(d.id.as_str()))
            .map(|d| (d.id.clone(), d.name.clone()))
            .collect(),
    }
}
