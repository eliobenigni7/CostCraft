//! What-if questions: changes laid over a version without touching it.

use costcraft_core::*;
use egui::{RichText, ScrollArea, Ui};

use crate::app::{Action, Cx, Page};
use crate::editors::{condition, condition_words, new_id, number};
use crate::results::View;
use crate::theme;
use crate::widgets::{
    Table, choose, col, count, dialog, empty, exact, field, link, page_title, primary, section,
    weak, wide,
};

#[derive(Default)]
pub struct Scenarios {
    selected: Option<Id>,
    creating: Option<(String, Id)>,
    scaling: Option<Scaling>,
}

/// A ledger adjustment being written: a new one, or the one at a position.
struct Scaling {
    at: Option<usize>,
    when: Condition,
    percent: Decimal,
}

impl Scenarios {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = cx.doc.state().clone();
        page_title(
            ui,
            "Scenarios",
            "Changes laid over one version to answer a what-if question. The version itself \
             stays as it is.",
        );
        if primary(ui, true, "New scenario…").clicked() {
            self.creating = Some((String::new(), cx.view.version.clone()));
        }
        if state.scenarios.is_empty() {
            self.create_dialog(ui, cx, &state);
            empty(
                ui,
                "No scenarios yet",
                "Create one, then change rules, drivers or cost objects while it is active: the \
                 changes stay in the scenario. Or raise and lower part of the ledger.",
            );
            return;
        }
        if !self
            .selected
            .as_ref()
            .is_some_and(|id| state.scenarios.iter().any(|s| s.id == *id))
        {
            let shown = cx.view.scenario.clone();
            self.selected = shown.or(state.scenarios.first().map(|s| s.id.clone()));
        }
        // After the check above, which would not know the scenario created here.
        self.create_dialog(ui, cx, &state);
        ui.add_space(4.0);
        let mut act = None;
        Table::new(
            "scenarios",
            vec![
                wide("Scenario", 200.0),
                col("Over version", 130.0),
                col("Changes", 80.0),
                col("", 250.0),
            ],
        )
        .row_height(30.0)
        .max_height(220.0)
        .show(ui, state.scenarios.len(), |row, i| {
            let s = &state.scenarios[i];
            let on = self.selected.as_ref() == Some(&s.id);
            if row.select(on, &format!("Scenario {}", s.name)).clicked() {
                self.selected = Some(s.id.clone());
            }
            let active = cx.view.scenario.as_ref() == Some(&s.id);
            row.text(if active {
                crate::widgets::bold(format!("{} (active)", s.name))
            } else {
                RichText::new(&s.name)
            });
            row.text(version_name(&state, &s.version));
            row.text(count(s.changes.len()));
            row.cell(|ui| {
                let text = if active { "Leave" } else { "Activate" };
                if ui
                    .button(text)
                    .accessible_name(format!("{text} {}", s.name))
                    .clicked()
                {
                    act = Some(Action::Look(view_of(cx.view, s, !active)));
                }
                if ui
                    .button("Compare to base")
                    .accessible_name(format!("Compare {} to its version", s.name))
                    .clicked()
                {
                    let (base, with) = (view_of(cx.view, s, false), view_of(cx.view, s, true));
                    act = Some(Action::CompareWith(base, with));
                }
            });
        });
        if let Some(action) = act {
            cx.act(action);
        }
        let selected = self.selected.clone();
        if let Some(s) = state
            .scenarios
            .iter()
            .find(|s| Some(&s.id) == selected.as_ref())
        {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| self.details(ui, cx, &state, s));
        }
    }

    fn details(&mut self, ui: &mut Ui, cx: &mut Cx, state: &State, scenario: &Scenario) {
        let put = |cx: &mut Cx, scenario: Scenario| {
            cx.act(Action::ApplyToDocument(vec![Command::PutScenario {
                scenario,
            }]));
        };
        section(ui, &format!("Changes in {}", scenario.name));
        if scenario.changes.is_empty() {
            weak(
                ui,
                "None yet. Activate the scenario and edit the model, or adjust the ledger here.",
            );
        } else {
            weak(ui, "They are applied from top to bottom.");
        }
        let model = &state.model;
        let mut gone = None;
        let mut edit = None;
        for (i, change) in scenario.changes.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized([24.0, theme::ROW], egui::Label::new((i + 1).to_string()));
                if link(ui, "Remove", &format!("Remove change {}", i + 1)).clicked() {
                    gone = Some(i);
                }
                if let Change::ScaleLedger { when, percent } = change
                    && link(ui, "Edit", &format!("Edit change {}", i + 1)).clicked()
                {
                    edit = Some(Scaling {
                        at: Some(i),
                        when: when.clone(),
                        percent: *percent,
                    });
                }
                ui.add(egui::Label::new(change_words(model, change)).truncate());
            });
        }
        if edit.is_some() {
            self.scaling = edit;
        }
        if let Some(i) = gone {
            let mut next = scenario.clone();
            next.changes.remove(i);
            put(cx, next);
        }
        ui.add_space(8.0);
        if self.scaling.is_none() {
            ui.horizontal(|ui| {
                if ui.button("Adjust the ledger…").clicked() {
                    self.scaling = Some(Scaling {
                        at: None,
                        when: Condition::default(),
                        percent: Decimal::ZERO,
                    });
                }
                if ui.button("Remove scenario").clicked() {
                    cx.act(Action::ApplyToDocument(vec![Command::RemoveScenario {
                        id: scenario.id.clone(),
                    }]));
                }
            });
        }
        let Some(scaling) = &mut self.scaling else {
            return;
        };
        section(ui, "Raise or lower part of the ledger");
        condition(ui, model, &mut scaling.when);
        if scaling.when.0.is_empty() {
            weak(ui, "Without clauses it changes every ledger line.");
        }
        ui.horizontal(|ui| {
            ui.label("Change by");
            number(ui, "Percentage", &mut scaling.percent, 80.0);
            ui.label("%");
            weak(ui, "A minus sign lowers the cost.");
        });
        ui.add_space(6.0);
        let mut close = false;
        ui.horizontal(|ui| {
            if primary(ui, !scaling.percent.is_zero(), "Put into the scenario").clicked() {
                let change = Change::ScaleLedger {
                    when: scaling.when.clone(),
                    percent: scaling.percent,
                };
                let mut next = scenario.clone();
                match scaling.at.filter(|i| *i < next.changes.len()) {
                    Some(i) => next.changes[i] = change,
                    None => next.changes.push(change),
                }
                put(cx, next);
                close = true;
            }
            close |= ui.button("Cancel").clicked();
        });
        if close {
            self.scaling = None;
        }
    }

    fn create_dialog(&mut self, ui: &mut Ui, cx: &mut Cx, state: &State) {
        let Some((name, version)) = &mut self.creating else {
            return;
        };
        let mut done = false;
        let mut create = false;
        let response = dialog(ui, "new scenario").show(ui.ctx(), |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new("New scenario").font(theme::display(18.0)));
            field(ui, "Name of the scenario", name, 300.0);
            let versions: Vec<(Id, String)> = state
                .versions
                .iter()
                .map(|v| (v.id.clone(), v.name.clone()))
                .collect();
            crate::widgets::captioned(ui, "Over version", |ui| {
                choose(ui, "Over version", version, &versions, 200.0);
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                create = primary(ui, !name.trim().is_empty(), "Create and activate").clicked();
                done = ui.button("Cancel").clicked();
            });
        });
        if create {
            let scenario = Scenario {
                id: new_id(name, |id| state.scenarios.iter().any(|s| s.id == id)),
                name: name.trim().into(),
                version: version.clone(),
                changes: vec![],
            };
            self.selected = Some(scenario.id.clone());
            let view = view_of(cx.view, &scenario, true);
            cx.act(Action::ApplyToDocument(vec![Command::PutScenario {
                scenario,
            }]));
            cx.act(Action::Look(view));
            cx.act(Action::Go(Page::Scenarios));
        }
        if create || done || response.should_close() {
            self.creating = None;
        }
    }
}

fn view_of(view: &View, scenario: &Scenario, active: bool) -> View {
    View {
        version: scenario.version.clone(),
        scenario: active.then(|| scenario.id.clone()),
        ..view.clone()
    }
}

fn version_name<'a>(state: &'a State, id: &'a str) -> &'a str {
    state
        .versions
        .iter()
        .find(|v| v.id == id)
        .map_or(id, |v| &v.name)
}

fn change_words(model: &Model, change: &Change) -> String {
    match change {
        Change::Command(command) => command.describe(),
        Change::ScaleLedger { when, percent } => {
            let what = if when.0.is_empty() {
                "every ledger line".to_string()
            } else {
                format!("ledger lines where {}", condition_words(model, when))
            };
            let verb = if percent.is_negative() {
                "Lower"
            } else {
                "Raise"
            };
            format!("{verb} {what} by {}%", exact(percent.abs()))
        }
    }
}
