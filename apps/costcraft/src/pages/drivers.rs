//! Metric values by cost object for one month. Unknown is not zero, and looks different.

use std::collections::BTreeSet;
use std::sync::Arc;

use costcraft_core::*;
use egui::{TextEdit, Ui};

use crate::app::{Action, Cx};
use crate::editors::{leaves, pick};
use crate::jobs::Memo;
use crate::widgets::{
    Table, captioned, choose, col, empty, exact, hatch, num, page_title, plural, read_number,
    search, weak, wide,
};

/// What to look at, for links from elsewhere.
#[derive(Clone, PartialEq, Debug)]
pub struct Focus {
    pub metric: Id,
    /// The first object, for metrics about pairs.
    pub source: Option<Id>,
    /// Only these objects.
    pub objects: Option<BTreeSet<Id>>,
}

type Key = (
    crate::results::Stage,
    Option<Id>,
    Period,
    Focus,
    Id,
    String,
    bool,
);

#[derive(Default)]
pub struct Drivers {
    focus: Option<Focus>,
    tier: Id,
    filter: String,
    only_unknown: bool,
    rows: Memo<Key, Vec<Line>>,
    /// The cell being typed in.
    editing: Option<(Id, String)>,
}

struct Line {
    id: Id,
    name: String,
    value: Option<Decimal>,
    /// The month before, to notice what does not belong.
    before: Option<Decimal>,
}

impl Drivers {
    pub fn focus(&mut self, focus: Focus) {
        *self = Self {
            focus: Some(focus),
            ..Self::default()
        };
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = cx.state.clone();
        let model = &state.model;
        let period = cx.view.to;
        page_title(
            ui,
            "Drivers",
            &format!(
                "Metric values of {period}, by which rules divide cost. A value that is unknown \
                 is not zero: rules say so instead of guessing."
            ),
        );
        if model.metrics.is_empty() || model.objects.is_empty() {
            empty(
                ui,
                "Nothing to measure yet",
                "Values belong to a metric and a cost object. Add both on the Model page.",
            );
            return;
        }
        let known = |id: &Id| model.metrics.iter().any(|m| m.id == *id);
        if !self.focus.as_ref().is_some_and(|f| known(&f.metric)) {
            self.focus = Some(Focus {
                metric: best_metric(&state, cx),
                source: None,
                objects: None,
            });
        }
        let mut focus = self.focus.clone().expect("just set");
        let metric = model
            .metrics
            .iter()
            .find(|m| m.id == focus.metric)
            .expect("just checked")
            .clone();
        let closed = state.is_closed(&cx.view.version, period);
        let table = state.metrics.get(&MetricKey {
            metric: metric.id.clone(),
            version: cx.view.version.clone(),
            period,
        });

        ui.horizontal_wrapped(|ui| {
            captioned(ui, "Metric", |ui| {
                let list: Vec<(Id, String)> = model
                    .metrics
                    .iter()
                    .map(|m| (m.id.clone(), m.name.clone()))
                    .collect();
                if choose(ui, "Metric", &mut focus.metric, &list, 160.0) {
                    focus.source = None;
                    focus.objects = None;
                    self.tier.clear();
                }
            });
            if metric.pair {
                captioned(ui, "Of", |ui| {
                    let mut id = focus.source.clone().unwrap_or_default();
                    let shown = model
                        .objects
                        .get(&id)
                        .map_or(String::new(), |o| o.name.clone());
                    if pick(ui, "First cost object", &mut id, &shown, 200.0, || {
                        sources(&state, &metric.id)
                    }) {
                        focus.source = Some(id);
                    }
                });
            }
            captioned(ui, if metric.pair { "On" } else { "Tier" }, |ui| {
                if !model.tiers.iter().any(|t| t.id == self.tier) {
                    self.tier = usual_tier(&state, &focus, &metric);
                }
                let list: Vec<(Id, String)> = model
                    .tiers
                    .iter()
                    .map(|t| (t.id.clone(), t.name.clone()))
                    .collect();
                choose(ui, "Tier of the cost objects", &mut self.tier, &list, 150.0);
            });
            captioned(ui, "Find", |ui| {
                search(ui, "Filter by name", &mut self.filter, 160.0);
            });
            captioned(ui, "", |ui| {
                ui.checkbox(&mut self.only_unknown, "Only unknown")
            });
            if !closed {
                captioned(ui, "", |ui| {
                    copy_menu(ui, cx, &state, &metric.id, period);
                });
            }
        });
        if let Some(objects) = &focus.objects {
            let text = format!(
                "Showing the {} that a rule asks about.",
                plural(objects.len(), "cost object", "cost objects")
            );
            let mut all = false;
            ui.horizontal(|ui| {
                weak(ui, text);
                all = ui.button("Show the whole tier").clicked();
            });
            if all {
                focus.objects = None;
            }
        }
        if closed {
            weak(
                ui,
                format!("{period} is closed: its values cannot change until it is reopened."),
            );
        }
        self.focus = Some(focus.clone());
        if metric.pair && focus.source.is_none() {
            empty(
                ui,
                "Choose the first cost object",
                &format!(
                    "{} is measured between two cost objects, such as the hours of a team on a \
                     project.",
                    metric.name
                ),
            );
            return;
        }
        ui.add_space(6.0);
        self.grid(ui, cx, &state, &metric, table, closed);
    }

    fn grid(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        state: &State,
        metric: &Metric,
        table: Option<&Arc<MetricTable>>,
        closed: bool,
    ) {
        let focus = self.focus.clone().expect("set by the caller");
        let period = cx.view.to;
        let previous = state
            .metrics
            .iter()
            .filter(|(k, _)| {
                k.metric == metric.id && k.version == cx.view.version && k.period < period
            })
            .max_by_key(|(k, _)| k.period);
        let key: Key = (
            cx.stage,
            cx.view.scenario.clone(),
            period,
            focus.clone(),
            self.tier.clone(),
            self.filter.clone(),
            self.only_unknown,
        );
        let at = |id: &Id| match &focus.source {
            Some(source) if metric.pair => (source.clone(), Some(id.clone())),
            _ => (id.clone(), None),
        };
        let (tier, filter, only_unknown) = (&self.tier, fold(&self.filter), self.only_unknown);
        let editing = self.editing.as_ref().map(|(id, _)| id.clone());
        let rows = self.rows.get(key, || {
            leaves(&state.model, tier)
                .into_iter()
                .filter(|(id, name)| {
                    fold(name).contains(&filter)
                        && focus.objects.as_ref().is_none_or(|o| o.contains(id))
                })
                .map(|(id, name)| Line {
                    value: table.and_then(|t| t.get(&at(&id))).copied(),
                    before: previous.and_then(|(_, t)| t.get(&at(&id))).copied(),
                    id,
                    name,
                })
                .filter(|l| !only_unknown || l.value.is_none() || editing.as_ref() == Some(&l.id))
                .collect()
        });
        let unknown = rows.iter().filter(|l| l.value.is_none()).count();
        let total: Decimal = rows.iter().filter_map(|l| l.value).sum();
        let unit = if metric.unit.is_empty() {
            metric.name.to_lowercase()
        } else {
            metric.unit.clone()
        };
        weak(
            ui,
            format!(
                "{} {unit} in {}, {unknown} unknown",
                exact(total),
                plural(rows.len(), "cost object", "cost objects"),
            ),
        );
        if rows.is_empty() {
            weak(ui, "Nothing matches.");
            return;
        }
        let before = previous.map_or("Before".to_string(), |(k, _)| k.period.to_string());
        let mut commit: Option<(Id, String)> = None;
        let editing = &mut self.editing;
        Table::new(
            "drivers",
            vec![
                wide("Cost object", 220.0),
                num(before, 130.0),
                num(format!("{period}, {unit}"), 170.0),
                col("", 200.0),
            ],
        )
        .row_height(28.0)
        .show(ui, rows.len(), |row, i| {
            let line = &rows[i];
            row.text(&line.name);
            row.weak(line.before.map_or("–".into(), exact));
            if closed {
                row.text(line.value.map_or("unknown".into(), exact));
                return;
            }
            let p = row.palette();
            row.cell(|ui| {
                let mine = editing.as_ref().is_some_and(|(id, _)| *id == line.id);
                let mut text = match editing {
                    Some((_, text)) if mine => text.clone(),
                    _ => line.value.map_or(String::new(), exact),
                };
                let edit = TextEdit::singleline(&mut text)
                    .desired_width(ui.available_width())
                    .margin(egui::Margin::symmetric(7, 3))
                    .align(egui::Align2::RIGHT_CENTER)
                    .hint_text("unknown");
                let response = ui
                    .add(edit)
                    .accessible_name(format!("{} of {}", metric.name, line.name));
                if line.value.is_none() && !mine {
                    let r = response.rect;
                    let strip = egui::Rect::from_min_max(
                        r.min + egui::vec2(1.0, 1.0),
                        egui::pos2(r.left() + 40.0, r.bottom() - 1.0),
                    );
                    hatch(ui, strip, p.line_strong);
                }
                if response.changed() {
                    *editing = Some((line.id.clone(), text.clone()));
                }
                if response.lost_focus() && mine {
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        *editing = None;
                    } else {
                        commit = Some((line.id.clone(), text));
                    }
                }
            });
            let typed = editing.as_ref().filter(|(id, _)| *id == line.id);
            let problem = typed
                .filter(|(_, t)| !t.trim().is_empty())
                .and_then(|(_, t)| read_number(t).err());
            if let Some(problem) = problem {
                row.text(egui::RichText::new(problem).color(p.error));
            } else if line.value.is_some_and(Decimal::is_negative) {
                row.weak("Negative: rules stop on it");
            } else if line.value.is_some_and(Decimal::is_zero) {
                row.weak("Known to be none");
            }
        });
        if let Some((id, text)) = commit {
            let value = if text.trim().is_empty() {
                Some(None)
            } else {
                read_number(&text).ok().map(Some)
            };
            // Text that is no number stays in the field with the reason beside it.
            let Some(value) = value else { return };
            self.editing = None;
            let old = table.and_then(|t| t.get(&at(&id))).copied();
            if value != old {
                let (object, to) = at(&id);
                cx.apply(Command::SetMetricValues {
                    metric: metric.id.clone(),
                    version: cx.view.version.clone(),
                    period,
                    values: vec![MetricValue { object, to, value }],
                    replace: false,
                });
            }
        }
    }
}

/// The metric most rules use, so that the page opens on something that matters.
fn best_metric(state: &State, cx: &Cx) -> Id {
    let model = &state.model;
    let used = |id: &str| {
        model
            .allocation_rules
            .iter()
            .filter(|r| matches!(&r.method, Method::Driver { metric, .. } if metric == id))
            .count()
    };
    let filled = |id: &str| {
        state
            .metrics
            .keys()
            .any(|k| k.metric == id && k.version == cx.view.version)
    };
    model
        .metrics
        .iter()
        .rev()
        .max_by_key(|m| (!m.pair, filled(&m.id), used(&m.id)))
        .map_or(String::new(), |m| m.id.clone())
}

/// Objects that already have pairs first, then every other one.
fn sources(state: &State, metric: &str) -> Vec<(Id, String)> {
    let measured: BTreeSet<&Id> = state
        .metrics
        .iter()
        .filter(|(k, _)| k.metric == metric)
        .flat_map(|(_, t)| t.keys().map(|(a, _)| a))
        .collect();
    let mut list: Vec<(Id, String)> = state
        .model
        .tiers
        .iter()
        .flat_map(|t| leaves(&state.model, &t.id))
        .collect();
    list.sort_by_key(|(id, _)| !measured.contains(id));
    list
}

/// The tier in which the metric has values or a rule looks for them.
fn usual_tier(state: &State, focus: &Focus, metric: &Metric) -> Id {
    let model = &state.model;
    let of = |id: &Id| model.objects.get(id).map(|o| o.tier.clone());
    let from_focus = focus.objects.iter().flatten().find_map(of);
    let from_values = || {
        state
            .metrics
            .iter()
            .filter(|(k, _)| k.metric == metric.id)
            .flat_map(|(_, t)| t.keys())
            .find_map(|(a, b)| of(b.as_ref().unwrap_or(a)))
    };
    let from_rules = || {
        let rule = model
            .allocation_rules
            .iter()
            .find(|r| matches!(&r.method, Method::Driver { metric: m, .. } if *m == metric.id))?;
        let at = model.tier_index(&rule.tier)? + usize::from(rule.reach == Reach::NextTier);
        model.tiers.get(at).map(|t| t.id.clone())
    };
    from_focus
        .or_else(from_values)
        .or_else(from_rules)
        .or(model.tiers.last().map(|t| t.id.clone()))
        .unwrap_or_default()
}

fn copy_menu(ui: &mut Ui, cx: &mut Cx, state: &State, metric: &Id, period: Period) {
    let others: Vec<(&MetricKey, &Arc<MetricTable>)> = state
        .metrics
        .iter()
        .filter(|(k, _)| {
            k.metric == *metric && !(k.version == cx.view.version && k.period == period)
        })
        .collect();
    ui.add_enabled_ui(!others.is_empty(), |ui| {
        ui.menu_button("Copy from…", |ui| {
            weak(ui, "Fills in what is unknown here. What you have stays.");
            for (key, table) in others.iter().rev().take(24) {
                let version = state
                    .versions
                    .iter()
                    .find(|v| v.id == key.version)
                    .map_or(key.version.as_str(), |v| &v.name);
                let text = format!("{version} {}", key.period);
                if !ui.button(&text).clicked() {
                    continue;
                }
                let here = state.metrics.get(&MetricKey {
                    metric: metric.clone(),
                    version: cx.view.version.clone(),
                    period,
                });
                let parents = state.model.parents();
                let known = |id: &Id| {
                    state.model.objects.contains_key(id) && !parents.contains(id.as_str())
                };
                let values: Vec<MetricValue> = table
                    .iter()
                    .filter(|(at, _)| here.is_none_or(|t| !t.contains_key(at)))
                    .filter(|((a, b), _)| known(a) && b.as_ref().is_none_or(known))
                    .map(|((a, b), value)| MetricValue {
                        object: a.clone(),
                        to: b.clone(),
                        value: Some(*value),
                    })
                    .collect();
                if values.is_empty() {
                    cx.act(Action::Refuse(format!(
                        "{text} has no value that is unknown in {period}."
                    )));
                } else {
                    cx.apply(Command::SetMetricValues {
                        metric: metric.clone(),
                        version: cx.view.version.clone(),
                        period,
                        values,
                        replace: false,
                    });
                }
            }
        });
    });
}
