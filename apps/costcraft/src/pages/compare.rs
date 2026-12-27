//! Two selections side by side, the largest differences first.

use std::sync::Arc;

use costcraft_core::*;
use egui::Ui;

use crate::app::Cx;
use crate::jobs::{Background, Memo};
use crate::results::{Stage, View, deliver_to, rest_shown};
use crate::theme::palette;
use crate::widgets::{
    Look, Sort, Table, bold, captioned, choose, empty, num, page_title, percent, search, weak, wide,
};

type Key = (Stage, View, View);
type Rows = Result<Arc<Vec<CompareRow>>, String>;
type TableKey = (Key, Id, String, Option<(usize, bool)>);

#[derive(Default)]
pub struct Compare {
    sides: Option<(View, View)>,
    tier: Id,
    filter: String,
    sort: Option<Sort>,
    rows: Background<Key, Rows>,
    table: Memo<TableKey, Vec<Line>>,
}

struct Line {
    row: CompareRow,
    a: Decimal,
    b: Decimal,
}

impl Compare {
    pub fn set(&mut self, a: View, b: View) {
        self.sides = Some((a, b));
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = cx.doc.state().clone();
        page_title(
            ui,
            "Compare",
            "Any two selections side by side: two months, actuals and budget, or a scenario and \
             its version.",
        );
        let (mut a, mut b) = self
            .sides
            .clone()
            .unwrap_or_else(|| proposed(&state, cx.view));
        a.repair(&state);
        b.repair(&state);
        ui.horizontal_wrapped(|ui| {
            side(ui, "First", &state, &mut a);
            ui.add_space(16.0);
            side(ui, "Second", &state, &mut b);
        });

        let model = &cx.state.model;
        if !model.tiers.iter().any(|t| t.id == self.tier) {
            self.tier = model.tiers.last().map_or(String::new(), |t| t.id.clone());
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let tiers: Vec<(Id, String)> = model
                .tiers
                .iter()
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect();
            choose(ui, "Tier to compare", &mut self.tier, &tiers, 180.0);
            search(ui, "Filter by name", &mut self.filter, 200.0);
            if ui.button("Swap selections").clicked() {
                std::mem::swap(&mut a, &mut b);
            }
        });
        self.sides = Some((a.clone(), b.clone()));

        let key: Key = (cx.stage, a.clone(), b.clone());
        self.rows.request(ui.ctx(), &key, || {
            let cache = cx.cache.clone();
            let (stage, state, a, b) = (cx.stage, state.clone(), a.clone(), b.clone());
            move || {
                let runs = |v: &View| {
                    cache
                        .runs(stage, &state, v)
                        .map_err(|f| format!("{}: {}", f.period, f.error))
                };
                let (a, b) = (runs(&a)?, runs(&b)?);
                let a: Vec<&Run> = a.iter().map(|r| &**r).collect();
                let b: Vec<&Run> = b.iter().map(|r| &**r).collect();
                Ok(Arc::new(compare(&a, &b)))
            }
        });
        ui.add_space(4.0);
        if self.rows.has_failed(&key) {
            weak(ui, "CostCraft met an internal error while comparing.");
            return;
        }
        let rows = match self.rows.latest() {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    weak(ui, "Calculating…");
                });
                return;
            }
            Some(Err(problem)) => {
                ui.colored_label(palette(ui).error, problem);
                return;
            }
            Some(Ok(rows)) => rows.clone(),
        };
        if !self.rows.is_current(&key) {
            ui.multiply_opacity(0.45);
        }
        let shown_key = self.rows.latest_key().expect("there are rows").clone();
        let decimals = model.settings.decimals;
        let (tier, wanted, sort) = (&self.tier, fold(&self.filter), self.sort);
        let table_key = (
            shown_key,
            tier.clone(),
            self.filter.clone(),
            sort.map(|s| (s.by, s.descending)),
        );
        let lines = self
            .table
            .get(table_key, || lines(&rows, tier, &wanted, sort, decimals));
        if lines.is_empty() {
            empty(
                ui,
                "Nothing to compare here",
                "Neither selection has cost in this tier that matches the filter.",
            );
            return;
        }
        let largest = lines
            .iter()
            .map(|l| l.row.delta().abs())
            .max()
            .unwrap_or(Decimal::ZERO);
        let (label_a, label_b) = labels(&state, &a, &b);
        let mut traced = None;
        Table::new(
            "compare",
            vec![
                wide("Cost object", 190.0),
                num(label_a, 140.0),
                num(label_b, 140.0),
                num("Change", 120.0),
                num("%", 74.0),
                wide("", 120.0),
            ],
        )
        .sort(&mut self.sort)
        .with_total()
        .show(ui, lines.len(), |row, i| {
            let plain = Look::plain(decimals);
            let Some(line) = lines.get(i) else {
                let sum = |f: &dyn Fn(&Line) -> Decimal| lines.iter().map(f).sum::<Decimal>();
                row.text(bold("Total"));
                let (a, b) = (sum(&|l| l.a), sum(&|l| l.b));
                let exact = (sum(&|l| l.row.a), sum(&|l| l.row.b));
                let strong = plain.strong(true);
                row.money(strong, a, exact.0);
                row.money(strong, b, exact.1);
                row.money(strong.signed(), b - a, exact.1 - exact.0);
                row.text(bold(percent(b - a, a.abs())));
                return;
            };
            let r = &line.row;
            let look = if is_stopped(r) {
                plain.stopped()
            } else {
                plain
            };
            match &r.object {
                Some(id) => {
                    if row.link(&r.name, &format!("Trace {}", r.name)) {
                        traced = Some(id.clone());
                    }
                }
                None => {
                    row.text(&r.name);
                }
            }
            row.money(look, line.a, r.a);
            row.money(look, line.b, r.b);
            row.money(plain.signed(), line.b - line.a, r.delta());
            row.text(if r.a.is_zero() && !r.b.is_zero() {
                "new".into()
            } else {
                percent(r.delta(), r.a.abs())
            });
            row.change_bar(r.delta(), largest);
        });
        if let Some(id) = traced {
            // The trace explains the second selection.
            cx.act(crate::app::Action::Look(b));
            cx.trace(TraceTarget::Object(id));
        }
    }
}

/// The version it is based on, or else the month before.
fn proposed(state: &State, view: &View) -> (View, View) {
    let mut a = view.clone();
    if view.scenario.is_some() {
        a.scenario = None;
    } else {
        let earlier = state
            .periods(&view.version)
            .into_iter()
            .rfind(|p| *p < view.from);
        if let Some(period) = earlier {
            (a.from, a.to) = (period, period);
        }
    }
    (a, view.clone())
}

fn side(ui: &mut Ui, name: &str, state: &State, view: &mut View) {
    let versions: Vec<(Id, String)> = state
        .versions
        .iter()
        .map(|v| (v.id.clone(), v.name.clone()))
        .collect();
    let lower = name.to_lowercase();
    captioned(ui, &format!("{name} selection"), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if choose(
                ui,
                &format!("Version of the {lower} selection"),
                &mut view.version,
                &versions,
                96.0,
            ) {
                view.scenario = None;
            }
            let list: Vec<(Period, String)> = state
                .periods(&view.version)
                .iter()
                .map(|p| (*p, p.to_string()))
                .collect();
            if choose(
                ui,
                &format!("First month of the {lower} selection"),
                &mut view.from,
                &list,
                78.0,
            ) {
                view.to = view.to.max(view.from);
            }
            weak(ui, "to");
            if choose(
                ui,
                &format!("Last month of the {lower} selection"),
                &mut view.to,
                &list,
                78.0,
            ) {
                view.from = view.from.min(view.to);
            }
            let mut scenarios = vec![(None, "No scenario".to_string())];
            scenarios.extend(
                state
                    .scenarios
                    .iter()
                    .filter(|s| s.version == view.version)
                    .map(|s| (Some(s.id.clone()), s.name.clone())),
            );
            if scenarios.len() > 1 {
                choose(
                    ui,
                    &format!("Scenario of the {lower} selection"),
                    &mut view.scenario,
                    &scenarios,
                    118.0,
                );
            }
        });
    });
}

/// Column titles: only what tells the two apart.
fn labels(state: &State, a: &View, b: &View) -> (String, String) {
    let words = |v: &View| {
        let mut parts = vec![];
        if a.version != b.version {
            let version = state.versions.iter().find(|x| x.id == v.version);
            parts.push(version.map_or(v.version.clone(), |x| x.name.clone()));
        }
        if (a.from, a.to) != (b.from, b.to) {
            parts.push(v.period_label());
        }
        if a.scenario != b.scenario {
            let scenario = state
                .scenarios
                .iter()
                .find(|s| Some(&s.id) == v.scenario.as_ref());
            parts.push(scenario.map_or("Without scenario".into(), |s| s.name.clone()));
        }
        parts.join(" ")
    };
    let (first, second) = (words(a), words(b));
    if first == second {
        ("First".into(), "Second".into())
    } else {
        (first, second)
    }
}

/// The other row without an object is that of periods whose model had no such tier.
fn is_stopped(row: &CompareRow) -> bool {
    row.object.is_none() && row.name.starts_with("Unallocated")
}

fn lines(
    rows: &[CompareRow],
    tier: &str,
    wanted: &str,
    sort: Option<Sort>,
    decimals: u8,
) -> Vec<Line> {
    let list: Vec<&CompareRow> = rows
        .iter()
        .filter(|r| r.tier == tier && !(r.a.is_zero() && r.b.is_zero()))
        .collect();
    // What arrived is rounded as in the tier's own table, and what stopped makes up the rest.
    let shown = |of: &dyn Fn(&CompareRow) -> Decimal| {
        let sum = |part: &dyn Fn(&CompareRow) -> bool| -> Decimal {
            list.iter().filter(|r| part(r)).map(|r| of(r)).sum()
        };
        let arrived = sum(&|r| r.object.is_some());
        let others = [arrived, sum(&|r| r.object.is_none() && !is_stopped(r))];
        let stopped = rest_shown(sum(&|_| true), &others, decimals);
        let objects: Vec<Decimal> = list
            .iter()
            .filter(|r| r.object.is_some())
            .map(|r| of(r))
            .collect();
        let mut objects = deliver_to(arrived.round(decimals), &objects, decimals).into_iter();
        list.iter()
            .map(|r| match r.object {
                Some(_) => objects.next().expect("one for each object"),
                None if is_stopped(r) => stopped,
                None => of(r).round(decimals),
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (shown(&|r| r.a), shown(&|r| r.b));
    let mut out: Vec<Line> = list
        .into_iter()
        .zip(a.into_iter().zip(b))
        .filter(|(r, _)| fold(&r.name).contains(wanted))
        .map(|(row, (a, b))| Line {
            row: row.clone(),
            a,
            b,
        })
        .collect();
    match sort {
        None => out.sort_by_key(|l| std::cmp::Reverse(l.row.delta().abs())),
        Some(s) => {
            let share = |l: &Line| {
                l.row
                    .delta()
                    .mul_div(Decimal::HUNDRED, l.row.a.abs())
                    .unwrap_or(Decimal::ZERO)
            };
            match s.by {
                0 => out.sort_by_key(|l| fold(&l.row.name)),
                1 => out.sort_by_key(|l| l.row.a),
                2 => out.sort_by_key(|l| l.row.b),
                3 => out.sort_by_key(|l| l.row.delta()),
                _ => out.sort_by_key(share),
            }
            if s.descending {
                out.reverse();
            }
        }
    }
    // Not an object: it closes the list, whatever the order.
    out.sort_by_key(|l| l.row.object.is_none());
    out
}
