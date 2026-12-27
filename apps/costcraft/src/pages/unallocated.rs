//! Every amount that stopped, by reason, each with a way to the thing that fixes it.

use std::collections::BTreeSet;

use costcraft_core::*;
use egui::{RichText, Ui};

use super::drivers::Focus;
use super::rules::rule_from_line;
use crate::app::{Action, Cx};
use crate::editors::{new_id, pick_object};
use crate::jobs::Memo;
use crate::results::{Results, Stage, View};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, bold, col, dialog, empty, field, num, page_title, percent, plural, primary,
    search, weak, wide,
};

#[derive(Default)]
pub struct UnallocatedPage {
    filter: String,
    table: Memo<((Stage, View), String), Vec<Entry>>,
    fix: Option<Fix>,
}

enum Entry {
    Reason {
        reason: Reason,
        count: usize,
        shown: Decimal,
        amount: Decimal,
    },
    /// Position in `Results::unallocated` and the figure as delivered.
    Line(usize, Decimal),
}

/// A ledger value that names no cost object, and what the user decides about it.
struct Fix {
    value: String,
    tier: Id,
    is_new: bool,
    known: Id,
    name: String,
    id: Id,
}

/// The trace of one line of the table.
pub fn target(line: &UnallocatedRow) -> TraceTarget {
    TraceTarget::Unallocated {
        object: line.object.clone(),
        reason: line.reason,
        rule: line.rule.clone(),
        detail: Some(line.detail.clone()),
    }
}

/// What to look at, in one sentence.
pub fn cause(line: &UnallocatedRow) -> String {
    let rule = &line.rule_name;
    let detail = &line.detail;
    match line.reason {
        Reason::NoMatch => "No assignment rule matches these lines".into(),
        Reason::NoRule => "No allocation rule takes this cost on".into(),
        Reason::Excluded | Reason::HeldBack => rule.clone(),
        Reason::UnknownValue => format!("“{detail}” names no cost object ({rule})"),
        Reason::NoTarget if detail.is_empty() => format!("{rule} finds no target"),
        Reason::NoTarget => format!("{rule} finds no target for “{detail}”"),
        Reason::MissingDriver if detail.is_empty() => {
            format!("{rule} has no driver value above zero")
        }
        Reason::MissingDriver => format!("{rule} has no driver value above zero for “{detail}”"),
        Reason::NegativeDriver => format!("{rule} has a negative driver at {detail}"),
        Reason::AboveAvailable => format!("{rule} claims {detail}"),
    }
}

fn explain(reason: Reason) -> &'static str {
    match reason {
        Reason::NoMatch => "Ledger lines that no assignment rule places.",
        Reason::Excluded => "Left out of the tiers by an assignment rule, on purpose.",
        Reason::NoRule => "Cost that arrived, but no rule moves it to the next tier.",
        Reason::NoTarget => "The rule selects no cost object that could receive it.",
        Reason::UnknownValue => {
            "The ledger names something the model does not know. Teach it the name, or add the \
             cost object."
        }
        Reason::MissingDriver => "Every target lacks a driver value, or has zero.",
        Reason::NegativeDriver => "One negative driver value stops everything the rule claimed.",
        Reason::AboveAvailable => "Fixed shares or amounts exceed what there is to divide.",
        Reason::HeldBack => "A rule keeps this back on purpose.",
    }
}

/// The driver values to look at for a line that stopped on them.
fn driver_focus(model: &Model, line: &UnallocatedRow) -> Option<Focus> {
    let rule = model
        .allocation_rules
        .iter()
        .find(|r| Some(&r.id) == line.rule.as_ref())?;
    let Method::Driver {
        metric,
        targets,
        matching,
    } = &rule.method
    else {
        return None;
    };
    let at = model.tier_index(&rule.tier)? + usize::from(rule.reach == Reach::NextTier);
    let wanted = fold(&line.detail);
    let objects: BTreeSet<Id> = model
        .select(&model.tiers.get(at)?.id, targets)
        .into_iter()
        .filter(|o| match line.reason {
            Reason::NegativeDriver => line.detail.split(", ").any(|id| id == o.id),
            _ => matching
                .as_ref()
                .is_none_or(|d| o.dimensions.get(d).map_or(String::new(), |v| fold(v)) == wanted),
        })
        .map(|o| o.id.clone())
        .collect();
    let pair = model.metrics.iter().any(|m| m.id == *metric && m.pair);
    Some(Focus {
        metric: metric.clone(),
        source: line.object.clone().filter(|_| pair),
        objects: Some(objects),
    })
}

/// The largest ledger line that no rule matched, as the start of a rule.
fn rule_from_unmatched(results: &Results) -> Option<AssignmentRule> {
    let mut best: Option<(Decimal, &Lines, usize)> = None;
    for (r, run) in results.runs.iter().enumerate() {
        for batch in &run.batches {
            for (line, cell) in batch.cells.iter().enumerate() {
                let unmatched = results.stops[r]
                    .get(cell)
                    .is_some_and(|i| run.unallocated[*i].reason == Reason::NoMatch);
                let size = batch.amount(line).abs();
                if unmatched && best.is_none_or(|(b, ..)| size > b) {
                    best = Some((size, &batch.batch.lines, line));
                }
            }
        }
    }
    best.map(|(_, lines, at)| rule_from_line(&results.model, lines, at))
}

impl UnallocatedPage {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let results = cx.results.expect("checked by the shell").clone();
        let decimals = results.decimals();
        page_title(
            ui,
            "Unallocated",
            &format!(
                "{} of the ledger total stopped before the last tier. It is shown where it \
                 stopped, never spread by guesswork.",
                percent(results.stopped, results.total)
            ),
        );
        if results.unallocated.is_empty() {
            empty(
                ui,
                "Everything is allocated",
                "All cost of this selection reaches the last tier.",
            );
            return;
        }
        super::closed_note(ui, cx);
        search(
            ui,
            "Filter by object, rule or value",
            &mut self.filter,
            280.0,
        );
        ui.add_space(4.0);
        let key = (results.key.clone(), self.filter.clone());
        let entries = self.table.get(key, || entries(&results, &self.filter));
        if entries.is_empty() {
            weak(ui, "Nothing matches the filter.");
            return;
        }
        let mut act = None;
        let mut fix = None;
        let mut traced = None;
        Table::new(
            "unallocated",
            vec![
                col("Stopped at", 190.0),
                wide("What to look at", 260.0),
                num("Amount", 112.0),
                num("Of ledger", 72.0),
                col("", 138.0),
            ],
        )
        .row_height(28.0)
        .show(ui, entries.len(), |row, i| {
            let (at, shown) = match &entries[i] {
                Entry::Reason {
                    reason,
                    count,
                    shown,
                    amount,
                } => {
                    let p = row.palette();
                    row.fill(p.frame);
                    row.text(bold(reason.label()));
                    row.weak(explain(*reason));
                    row.money(
                        Look::plain(decimals).stopped().strong(true),
                        *shown,
                        *amount,
                    );
                    row.text(percent(*amount, results.total));
                    row.weak(plural(*count, "place", "places"));
                    return;
                }
                Entry::Line(at, shown) => (*at, *shown),
            };
            let line = &results.unallocated[at];
            row.indented(1, line.object_name.as_str());
            row.text(cause(line));
            let name = format!("{} at {}", line.reason.label(), line.object_name);
            let look = Look::plain(decimals).stopped();
            if row.figure(look, shown, line.amount, &name) {
                traced = Some(target(line));
            }
            row.weak(percent(line.amount, results.total));
            let (text, action) = remedy(&results, line);
            let clicked = row.cell(|ui| {
                ui.button(text)
                    .accessible_name(format!("{text}: {} at {}", cause(line), line.object_name))
                    .clicked()
            });
            if clicked {
                match action {
                    Remedy::Act(build) => act = build(),
                    Remedy::Name => fix = Some(at),
                }
            }
        });
        if let Some(target) = traced {
            cx.trace(target);
        }
        if let Some(action) = act {
            cx.act(action);
        }
        if let Some(at) = fix {
            self.fix = start_fix(&results.model, &results.unallocated[at]);
        }
        self.fix_dialog(ui, cx);
    }

    fn fix_dialog(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(fix) = &mut self.fix else { return };
        let model = cx.model();
        let tier_name = model
            .tiers
            .iter()
            .find(|t| t.id == fix.tier)
            .map_or(fix.tier.clone(), |t| t.name.clone());
        let mut done = false;
        let mut command = None;
        let response = dialog(ui, "unknown value").show(ui.ctx(), |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(format!("What is “{}”?", fix.value)).font(theme::display(18.0)));
            weak(
                ui,
                format!("The ledger uses this name, and no cost object in {tier_name} has it."),
            );
            ui.add_space(8.0);
            ui.radio_value(
                &mut fix.is_new,
                false,
                "Another name for an existing cost object",
            );
            if !fix.is_new {
                ui.indent("known", |ui| {
                    pick_object(ui, "Cost object", model, &fix.tier, &mut fix.known, 300.0);
                });
            }
            ui.radio_value(
                &mut fix.is_new,
                true,
                format!("A new cost object in {tier_name}"),
            );
            if fix.is_new {
                ui.indent("new", |ui| {
                    field(ui, "Name", &mut fix.name, 280.0);
                    field(ui, "Id", &mut fix.id, 280.0)
                        .on_hover_text("Ids never change once other things refer to them");
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ready = if fix.is_new {
                    !fix.name.trim().is_empty() && !model.objects.contains_key(&fix.id)
                } else {
                    !fix.known.is_empty()
                };
                let text = if fix.is_new {
                    "Create cost object"
                } else {
                    "Add this name"
                };
                if primary(ui, ready, text).clicked() {
                    command = resolve(model, fix);
                    done = true;
                }
                if ui.button("Cancel").clicked() {
                    done = true;
                }
                if fix.is_new && model.objects.contains_key(&fix.id) {
                    ui.colored_label(palette(ui).error, "This id is taken.");
                }
            });
        });
        if done || response.should_close() {
            self.fix = None;
        }
        if let Some(command) = command {
            cx.apply(command);
        }
    }
}

fn start_fix(model: &Model, line: &UnallocatedRow) -> Option<Fix> {
    let at = match &line.tier {
        None => 0,
        Some(tier) => model.tier_index(tier)? + 1,
    };
    Some(Fix {
        value: line.detail.clone(),
        tier: model.tiers.get(at)?.id.clone(),
        is_new: false,
        known: String::new(),
        name: line.detail.clone(),
        id: new_id(&line.detail, |id| model.objects.contains_key(id)),
    })
}

fn resolve(model: &Model, fix: &Fix) -> Option<Command> {
    let object = if fix.is_new {
        let name = fix.name.trim().to_string();
        let known = fold(&name) == fold(&fix.value) || fold(&fix.id) == fold(&fix.value);
        CostObject {
            id: fix.id.trim().into(),
            aliases: if known {
                vec![]
            } else {
                vec![fix.value.clone()]
            },
            name,
            tier: fix.tier.clone(),
            ..Default::default()
        }
    } else {
        let mut object = model.objects.get(&fix.known)?.clone();
        object.aliases.push(fix.value.clone());
        object
    };
    Some(Command::PutObject { object })
}

enum Remedy<'a> {
    Act(Box<dyn FnOnce() -> Option<Action> + 'a>),
    /// Settle an unknown name in a dialog.
    Name,
}

fn remedy<'a>(results: &'a Results, line: &'a UnallocatedRow) -> (&'static str, Remedy<'a>) {
    let open_rule = move || {
        let id = line.rule.clone()?;
        Some(if line.object.is_none() {
            Action::EditAssignment(id)
        } else {
            Action::EditAllocation(id)
        })
    };
    match line.reason {
        Reason::UnknownValue => ("Name it…", Remedy::Name),
        Reason::NoMatch => (
            "Create a rule…",
            Remedy::Act(Box::new(|| {
                rule_from_unmatched(results).map(Action::NewAssignment)
            })),
        ),
        Reason::NoRule => (
            "Create a rule…",
            Remedy::Act(Box::new(|| {
                let source = line.object.clone()?;
                Some(Action::NewAllocation(super::rules::empty_allocation(
                    &results.model,
                    line.tier.as_ref()?,
                    Selection::List(vec![source]),
                )))
            })),
        ),
        Reason::MissingDriver | Reason::NegativeDriver => (
            "Go to its drivers",
            Remedy::Act(Box::new(|| {
                driver_focus(&results.model, line).map(Action::Drivers)
            })),
        ),
        _ => ("Open the rule", Remedy::Act(Box::new(open_rule))),
    }
}

fn entries(results: &Results, filter: &str) -> Vec<Entry> {
    let shown = &results.stops_shown;
    let wanted = fold(filter);
    let mut out = Vec::new();
    for reason in Reason::ALL {
        let lines: Vec<usize> = (0..results.unallocated.len())
            .filter(|i| results.unallocated[*i].reason == reason)
            .filter(|i| {
                let u = &results.unallocated[*i];
                [&u.object_name, &u.rule_name, &u.detail]
                    .iter()
                    .any(|t| fold(t).contains(&wanted))
            })
            .collect();
        if lines.is_empty() {
            continue;
        }
        out.push(Entry::Reason {
            reason,
            count: lines.len(),
            shown: lines.iter().map(|i| shown[*i]).sum(),
            amount: lines.iter().map(|i| results.unallocated[*i].amount).sum(),
        });
        out.extend(lines.into_iter().map(|i| Entry::Line(i, shown[i])));
    }
    out
}
