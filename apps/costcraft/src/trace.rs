//! The panel that explains a figure, from its last move back to the ledger lines.

use std::sync::Arc;

use costcraft_core::*;
use egui::{Align, Button, Label, Layout, RichText, Ui, vec2};

use crate::app::{Action, Cx};
use crate::jobs::Background;
use crate::results::{Results, Sides, Stage, View, deliver_to, refs};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, exact, exact_money, grouped, headline, link, num, plural, section, weak, wide,
};

type Asked = (Stage, View, Target);

/// What the panel explains.
#[derive(Clone, PartialEq)]
enum Target {
    Figure(TraceTarget),
    Cell(Box<Behind>),
}

/// One figure of a report, by the members of its row and column.
#[derive(Clone, PartialEq)]
pub struct Behind {
    pub title: String,
    pub filters: Vec<String>,
    pub analysis: Analysis,
    /// Set for the side that a report compares with.
    pub against: Option<Against>,
    pub at: Vec<(Axis, Key)>,
    /// The figure as the report shows it, and how many rounded figures it adds up.
    pub shown: Decimal,
    pub parts: usize,
}

#[derive(Default)]
pub struct TracePanel {
    /// The figures opened one from another; the last is shown.
    path: Vec<Target>,
    found: Background<Asked, Result<Arc<Found>, String>>,
}

/// A trace in the words of the page.
struct Found {
    title: String,
    about: String,
    amount: Decimal,
    /// The amount as delivered: the lines add up to it.
    shown: Decimal,
    entries: Vec<Entry>,
    warned: Vec<String>,
    /// What the lines were read from.
    runs: Vec<Arc<Run>>,
    lines: Vec<Line>,
}

enum Entry {
    /// Steps that arrive at one tier.
    Tier(String),
    /// The amount is also there as delivered.
    Step(Step, Decimal),
}

#[derive(Clone)]
struct Step {
    period: Period,
    from: Id,
    from_name: String,
    to_name: String,
    rule: Id,
    rule_name: String,
    basis: String,
    amount: Decimal,
}

struct Line {
    run: u32,
    at: LineShare,
    /// As delivered: they add up to the figure.
    shown: Decimal,
}

impl TracePanel {
    pub fn open(&mut self, target: TraceTarget) {
        self.push(Target::Figure(target));
    }

    pub fn open_cell(&mut self, cell: Behind) {
        self.push(Target::Cell(Box::new(cell)));
    }

    fn push(&mut self, target: Target) {
        if self.path.last() != Some(&target) {
            self.path.push(target);
        }
    }

    pub fn close(&mut self) {
        self.path.clear();
    }

    pub fn is_open(&self) -> bool {
        !self.path.is_empty()
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(target) = self.path.last().cloned() else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Trace").font(theme::display(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button("Close")
                    .accessible_name("Close the trace")
                    .clicked()
                {
                    cx.act(Action::CloseTrace);
                }
                if self.path.len() > 1 && ui.button("Back").clicked() {
                    self.path.pop();
                }
            });
        });
        let Some(results) = cx.results.cloned() else {
            weak(ui, "There are no figures to trace.");
            return;
        };
        let key = (cx.stage, cx.view.clone(), target.clone());
        if cx.fresh {
            self.found.request(ui.ctx(), &key, || {
                let (results, cache) = (results.clone(), cx.cache.clone());
                let (stage, state) = (cx.stage, cx.doc.state().clone());
                move || {
                    match &target {
                        Target::Figure(target) => find(&results, target),
                        Target::Cell(cell) => {
                            let view = &results.key.1;
                            let sides = cache.sides(stage, &state, view, cell.against.as_ref())?;
                            behind(&state, cell, sides)
                        }
                    }
                    .map(Arc::new)
                }
            });
        }
        if self.found.has_failed(&key) {
            weak(
                ui,
                "CostCraft met an internal error while tracing this figure.",
            );
            return;
        }
        let Some(found) = self.found.latest().filter(|_| self.found.is_current(&key)) else {
            ui.horizontal(|ui| {
                ui.spinner();
                weak(ui, "Tracing…");
            });
            return;
        };
        match found {
            Ok(found) => {
                let found = found.clone();
                self.found(ui, cx, &results, &found);
            }
            Err(problem) => {
                ui.colored_label(palette(ui).error, problem);
            }
        }
    }

    fn found(&mut self, ui: &mut Ui, cx: &mut Cx, results: &Results, found: &Found) {
        let p = palette(ui);
        let decimals = results.decimals();
        ui.add_space(8.0);
        ui.add(Label::new(RichText::new(&found.title).font(theme::display(15.0))).wrap());
        weak(ui, &found.about);
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{} {}",
                headline(found.shown, decimals),
                results.model.settings.currency
            ))
            .font(theme::display(24.0)),
        )
        .on_hover_text(format!("Exactly {}", exact(found.amount)));

        let mut open = None;
        if !found.entries.is_empty() {
            section(ui, "How it got here");
            let room = (ui.available_height() * 0.5).max(150.0);
            Table::new(
                "steps",
                vec![wide("Move and rule", 160.0), num("Amount", 104.0)],
            )
            .row_height(42.0)
            .max_height(room)
            .show(ui, found.entries.len(), |row, i| match &found.entries[i] {
                Entry::Tier(name) => {
                    row.cell(|ui| {
                        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                            ui.add_space(4.0);
                            ui.add(
                                Label::new(
                                    RichText::new(name).font(theme::display(13.0)).color(p.weak),
                                )
                                .truncate(),
                            );
                        });
                    });
                }
                Entry::Step(step, shown) => {
                    row.cell(|ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.spacing_mut().interact_size.y = 17.0;
                            ui.spacing_mut().button_padding.y = 0.0;
                            ui.add_space(3.0);
                            let text = format!("{} → {}", step.from_name, step.to_name);
                            let button = Button::new(&text)
                                .frame(false)
                                .truncate()
                                .min_size(vec2(0.0, 17.0));
                            if ui
                                .add(button)
                                .accessible_name(format!("Trace {}", step.from_name))
                                .on_hover_text(format!("{text}\nClick to trace {}", step.from_name))
                                .clicked()
                            {
                                open = Some(TraceTarget::Object(step.from.clone()));
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.add(
                                    Label::new(RichText::new(&step.basis).color(p.weak)).truncate(),
                                );
                                let name = format!("Open rule {}", step.rule_name);
                                if link(ui, &step.rule_name, &name).clicked() {
                                    cx.act(Action::EditAllocation(step.rule.clone()));
                                }
                            });
                        });
                    });
                    row.money(Look::plain(decimals), *shown, step.amount);
                }
            });
        }

        for text in found.warned.iter().take(3) {
            ui.add_space(4.0);
            ui.add(Label::new(RichText::new(text).color(p.weak)).wrap());
        }
        if found.warned.len() > 3 {
            weak(ui, format!("and {} more warnings", found.warned.len() - 3));
        }

        section(
            ui,
            &format!(
                "From {}",
                plural(found.lines.len(), "ledger line", "ledger lines")
            ),
        );
        Table::new(
            "trace lines",
            vec![wide("Line", 160.0), num("Its share", 104.0)],
        )
        .row_height(42.0)
        .with_total()
        .show(ui, found.lines.len(), |row, i| {
            let Some(line) = found.lines.get(i) else {
                row.text(crate::widgets::bold("Total"));
                row.money(
                    Look::plain(decimals).strong(true),
                    found.shown,
                    found.amount,
                );
                return;
            };
            let batch = &found.runs[line.run as usize].batches[line.at.batch as usize];
            let at = line.at.line as usize;
            let words = line_words(&batch.batch.lines, at);
            let whole = batch.amount(at);
            let origin = format!(
                "{} row {}, whole line {}",
                batch.batch.file_name,
                batch.batch.lines.rows[at],
                grouped(whole, decimals)
            );
            row.cell(|ui| {
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.add_space(4.0);
                    ui.add(Label::new(words).truncate());
                    ui.add(Label::new(RichText::new(origin).color(p.weak)).truncate());
                });
            });
            row.money(Look::plain(decimals), line.shown, line.at.share);
        });
        if let Some(target) = open {
            self.open(target);
        }
    }
}

/// What a line says about itself, for a narrow column.
pub fn line_words(lines: &Lines, at: usize) -> String {
    let words: Vec<&str> = lines
        .dimensions
        .values()
        .map(|c| c.get(at))
        .filter(|v| !v.is_empty())
        .collect();
    if words.is_empty() {
        "No dimensions".into()
    } else {
        words.join(", ")
    }
}

/// The ledger lines behind a figure of a report.
fn behind(state: &State, cell: &Behind, sides: Sides) -> Result<Found, String> {
    let runs = match cell.against {
        Some(_) => sides.against,
        None => sides.runs,
    };
    let decimals = runs.last().map_or(2, |r| r.model.settings.decimals);
    let lines = pivot_lines(&refs(&runs), &cell.analysis, &cell.at).map_err(|e| e.to_string())?;
    let shares: Vec<Decimal> = lines.iter().map(|(_, l)| l.share).collect();
    let amount: Decimal = shares.iter().copied().sum();
    // The report rounds each figure to fit its column, by less than one unit. A larger distance
    // means that the model or the months have changed since it was opened.
    let most = cell.parts as f64 * 0.1f64.powi(decimals.into());
    let fits = (cell.shown - amount).to_f64().abs() < most;
    let shown = if fits {
        cell.shown
    } else {
        amount.round(decimals)
    };
    let lines = lines
        .into_iter()
        .zip(deliver_to(shown, &shares, decimals))
        .map(|((run, at), shown)| Line {
            run: run as u32,
            at,
            shown,
        })
        .collect();
    let keys: Vec<RunKey> = runs.iter().map(|r| r.key.clone()).collect();
    let mut about = vec![series_name(state, &keys)];
    about.extend(cell.filters.iter().cloned());
    Ok(Found {
        title: cell.title.clone(),
        about: about.join(". "),
        amount,
        shown,
        entries: vec![],
        warned: vec![],
        runs,
        lines,
    })
}

fn find(results: &Results, target: &TraceTarget) -> Result<Found, String> {
    let several = results.runs.len() > 1;
    let mut amount = Decimal::ZERO;
    let mut steps: Vec<(usize, Step)> = Vec::new();
    let mut lines = Vec::new();
    let mut warned = Vec::new();
    let runs = refs(&results.runs);
    for (r, found) in trace_all(&runs, target).map_err(|e| e.to_string())? {
        let run = runs[r];
        amount += found.amount;
        steps.extend(found.steps.iter().map(|s| {
            let RuleRef::Allocation(rule) = s.rule else {
                unreachable!("only allocation rules move cost between objects");
            };
            let rule = &run.model.allocation_rules[rule as usize];
            let mut basis = basis(&run.model, rule, s);
            if several {
                basis = format!("{}: {basis}", run.key.period);
            }
            let step = Step {
                period: run.key.period,
                from: run.objects[s.from as usize].id.clone(),
                from_name: run.object_name(s.from).into(),
                to_name: run.object_name(s.to).into(),
                rule: rule.id.clone(),
                rule_name: rule.name.clone(),
                basis,
                amount: s.amount,
            };
            (run.objects[s.to as usize].tier, step)
        }));
        lines.extend(found.lines.into_iter().map(|at| (r as u32, at)));
    }
    // What shaped the division without stopping any cost.
    for warning in crate::pages::rules::warnings(results) {
        let used = steps
            .iter()
            .any(|(_, s)| s.rule == warning.rule && s.period == warning.period);
        if used {
            let month = if several {
                format!("{}: ", warning.period)
            } else {
                String::new()
            };
            warned.push(format!("{month}{}: {}", warning.rule_name, warning.text));
        }
    }
    steps.sort_by_key(|(tier, s)| (std::cmp::Reverse(*tier), std::cmp::Reverse(s.amount.abs())));
    let mut entries = Vec::new();
    for group in steps.chunk_by(|a, b| a.0 == b.0) {
        let tier = results.model.tiers.get(group[0].0);
        entries.push(Entry::Tier(format!(
            "Into {}",
            tier.map_or("", |t| &t.name)
        )));
        let amounts: Vec<Decimal> = group.iter().map(|(_, s)| s.amount).collect();
        let (_, shown) = deliver(&amounts, results.decimals());
        let steps = group.iter().zip(shown);
        entries.extend(steps.map(|((_, step), shown)| Entry::Step(step.clone(), shown)));
    }
    lines.sort_by_key(|(_, l)| std::cmp::Reverse(l.share.abs()));
    let shares: Vec<Decimal> = lines.iter().map(|(_, l)| l.share).collect();
    let (_, shown) = deliver(&shares, results.decimals());
    let (title, about) = words(results, target);
    Ok(Found {
        title,
        about,
        amount,
        shown: amount.round(results.decimals()),
        entries,
        warned,
        runs: results.runs.clone(),
        lines: lines
            .into_iter()
            .zip(shown)
            .map(|((run, at), shown)| Line { run, at, shown })
            .collect(),
    })
}

fn words(results: &Results, target: &TraceTarget) -> (String, String) {
    let name = |id: &Id| results.object_name(id).to_string();
    match target {
        TraceTarget::Object(id) => (
            name(id),
            "Its cost after what it received from peers and passed to them".into(),
        ),
        TraceTarget::Arrived(id) => (
            name(id),
            "What arrived from the tier before or the ledger, before peers".into(),
        ),
        TraceTarget::Move { from, to } => (
            format!("{} → {}", name(from), name(to)),
            "What one cost object passed to the other".into(),
        ),
        TraceTarget::Unallocated {
            object,
            reason,
            detail,
            ..
        } => {
            let place = object.as_ref().map_or("the ledger".into(), name);
            let detail = detail
                .as_ref()
                .filter(|d| !d.is_empty())
                .map_or(String::new(), |d| format!(": {d}"));
            (
                format!("{}{detail}", reason.label()),
                format!("Unallocated cost that stopped at {place}"),
            )
        }
    }
}

/// Why the target got this part: `300 of 580 users`.
fn basis(model: &Model, rule: &AllocationRule, step: &TraceStep) -> String {
    match &rule.method {
        Method::Driver { metric, .. } => {
            let unit = model
                .metrics
                .iter()
                .find(|m| m.id == *metric)
                .map_or(metric.clone(), |m| {
                    if m.unit.is_empty() {
                        m.name.to_lowercase()
                    } else {
                        m.unit.clone()
                    }
                });
            format!(
                "{} of {} {unit}",
                exact(step.weight),
                exact(step.weight_total)
            )
        }
        Method::Shares(_) => format!("{}% of what was left", exact(step.weight)),
        Method::Amounts(_) => format!(
            "Fixed at {}, of {} available",
            exact_money(step.weight),
            exact_money(step.weight_total)
        ),
        Method::Follow { dimension } => format!(
            "Follows {}",
            crate::editors::dimension_name(model, dimension).to_lowercase()
        ),
        Method::Hold { .. } => "Held back".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::RunCache;

    #[test]
    fn the_lines_behind_every_figure_of_a_report_add_up_to_it() {
        let doc = costcraft_io::sample_document(300);
        let state = doc.state();
        let view = View {
            from: "2026-01".parse().unwrap(),
            to: "2026-03".parse().unwrap(),
            ..View::start(state)
        };
        let (cache, stage) = (RunCache::default(), Stage::default());
        let mut seen = 0;
        for report in standard_reports(state) {
            let answer = cache.answer(stage, state, &view, &report).unwrap();
            for row in (0..answer.pivot.rows.len()).map(Some).chain([None]) {
                for column in (0..answer.pivot.columns.len()).map(Some).chain([None]) {
                    let cell = crate::pages::reports::behind(&answer, row, column).unwrap();
                    if cell.at.iter().any(|(_, k)| *k == Key::Others) {
                        continue;
                    }
                    let sides = cache.sides(stage, state, &view, cell.against.as_ref());
                    let found = behind(state, &cell, sides.unwrap()).unwrap();
                    let sum: Decimal = found.lines.iter().map(|l| l.shown).sum();
                    assert_eq!(found.shown, cell.shown, "{}: {}", report.id, cell.title);
                    assert_eq!(sum, cell.shown, "{}: {}", report.id, cell.title);
                    seen += 1;
                }
            }
        }
        assert!(seen > 100);
    }
}
