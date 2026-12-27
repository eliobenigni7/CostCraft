//! The rules in the order they run, in one sentence each, with what they did and a form.

use std::collections::HashSet;

use costcraft_core::*;
use egui::{Align, Button, Label, Layout, RichText, ScrollArea, Ui, vec2};

use super::drivers::Focus;
use crate::app::{Action, Cx};
use crate::editors::{
    Drafts, condition, condition_words, dimension_name, dimension_options, leaves, new_id, number,
    pick_object, portions, selection, selection_words, validity,
};
use crate::jobs::{Background, Memo};
use crate::results::{Claim, Results, Stage, View, claims};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, bold, captioned, choose, col, exact, exact_money, field, grouped, link, num,
    page_title, plural, primary, section, split, weak, wide,
};

#[derive(Clone, PartialEq)]
enum Selected {
    Assignment(Id),
    Allocation(Id),
}

type Members = (Stage, View, Id, Selection);

#[derive(Default)]
pub struct Rules {
    selected: Option<Selected>,
    assignment: Drafts<AssignmentRule>,
    allocation: Drafts<AllocationRule>,
    sources: Memo<Members, Vec<String>>,
    targets: Memo<Members, Vec<String>>,
    /// What an assignment rule being edited would decide.
    trial: Background<((Stage, View), AssignmentRule), Claim>,
}

/// One line of the list.
enum Item<'a> {
    Head {
        title: String,
        tier: Option<&'a Tier>,
    },
    Assignment(usize, &'a AssignmentRule),
    /// Position in the model's list, and among the rules of its tier.
    Allocation(usize, usize, &'a AllocationRule),
    New(Selected, String),
}

impl Rules {
    pub fn pending(&self) -> usize {
        self.assignment.dirty() + self.allocation.dirty()
    }

    pub fn edit_assignment(&mut self, id: Id) {
        self.selected = Some(Selected::Assignment(id));
    }

    pub fn edit_allocation(&mut self, id: Id) {
        self.selected = Some(Selected::Allocation(id));
    }

    pub fn new_assignment(&mut self, rule: AssignmentRule) {
        self.selected = Some(Selected::Assignment(rule.id.clone()));
        self.assignment.add(rule.id.clone(), rule);
    }

    pub fn new_allocation(&mut self, rule: AllocationRule) {
        self.selected = Some(Selected::Allocation(rule.id.clone()));
        self.allocation.add(rule.id.clone(), rule);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(
            ui,
            "Rules",
            "The first assignment rule that matches a line decides. The allocation rules of a \
             cost object run in this order, each on what the earlier ones did not claim.",
        );
        super::closed_note(ui, cx);
        // Brings the open form in line with the document, or finds that it is gone.
        let model = cx.state.model.clone();
        let gone = match &self.selected {
            None => false,
            Some(Selected::Assignment(id)) => {
                let now = model.assignment_rules.iter().find(|r| r.id == *id);
                self.assignment.open(id, now).is_none()
            }
            Some(Selected::Allocation(id)) => {
                let now = model.allocation_rules.iter().find(|r| r.id == *id);
                self.allocation.open(id, now).is_none()
            }
        };
        if gone {
            self.selected = None;
        }
        let mut select = None;
        if self.selected.is_none() {
            self.list(ui, cx, &model, &mut select);
        } else if ui.available_width() < 860.0 {
            if ui.button("Back to all rules").clicked() {
                self.selected = None;
            } else {
                self.form(ui, cx, &model);
            }
        } else {
            let width = (ui.available_width() * 0.42).clamp(400.0, 520.0);
            let me = std::cell::RefCell::new((&mut *self, &mut *cx));
            split(
                ui,
                width,
                |ui| {
                    let (page, cx) = &mut *me.borrow_mut();
                    page.list(ui, cx, &model, &mut select);
                },
                |ui| {
                    let (page, cx) = &mut *me.borrow_mut();
                    page.form(ui, cx, &model);
                },
            );
        }
        if let Some(selected) = select {
            self.selected = selected;
        }
    }

    fn items<'a>(&self, model: &'a Model) -> Vec<Item<'a>> {
        let mut out = vec![Item::Head {
            title: format!(
                "Ledger → {}",
                model.tiers.first().map_or("first tier", |t| &t.name)
            ),
            tier: None,
        }];
        let rules = model.assignment_rules.iter().enumerate();
        out.extend(rules.map(|(i, r)| Item::Assignment(i, r)));
        out.extend(
            self.assignment
                .new_items()
                .map(|r| Item::New(Selected::Assignment(r.id.clone()), r.name.clone())),
        );
        for (t, tier) in model.tiers.iter().enumerate() {
            out.push(Item::Head {
                title: match model.tiers.get(t + 1) {
                    Some(next) => format!("{} → {}", tier.name, next.name),
                    None => format!("Between {}", tier.name.to_lowercase()),
                },
                tier: Some(tier),
            });
            let rules = model
                .allocation_rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.tier == tier.id);
            out.extend(
                rules
                    .enumerate()
                    .map(|(at, (i, r))| Item::Allocation(i, at, r)),
            );
            out.extend(
                self.allocation
                    .new_items()
                    .filter(|r| r.tier == tier.id)
                    .map(|r| Item::New(Selected::Allocation(r.id.clone()), r.name.clone())),
            );
        }
        out
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        model: &Model,
        select: &mut Option<Option<Selected>>,
    ) {
        let items = self.items(model);
        let results = cx.results.cloned();
        let decimals = model.settings.decimals;
        let p = palette(ui);
        let narrow = ui.available_width() < 700.0;
        let mut columns = vec![col("", 66.0), wide("Rule", 210.0), num("Claimed", 104.0)];
        if !narrow {
            columns.push(num("Moved", 104.0));
        }
        columns.push(num("Unallocated", 100.0));
        let mut act = None;
        Table::new("rules", columns)
            .row_height(42.0)
            .show(ui, items.len(), |row, i| {
                let (selected, at, siblings, name, words, dirty) = match &items[i] {
                    Item::Head { title, tier } => {
                        row.skip();
                        row.cell(|ui| {
                            ui.add_space(-66.0);
                        });
                        let rect = row.rect;
                        let title_at = egui::pos2(rect.left() + 5.0, rect.bottom() - 13.0);
                        row.paint_text(title_at, title, theme::strong(), p.ink);
                        let which = tier.map_or("assignment".into(), |t| t.name.to_lowercase());
                        if !narrow {
                            row.skip();
                        }
                        row.skip();
                        let clicked = row.corner(110.0, |ui| {
                            ui.button("New rule")
                                .accessible_name(format!("New rule: {which}"))
                                .clicked()
                        });
                        if clicked {
                            act = Some(match tier {
                                None => Action::NewAssignment(empty_assignment(model)),
                                Some(t) => Action::NewAllocation(empty_allocation(
                                    model,
                                    &t.id,
                                    Selection::All,
                                )),
                            });
                        }
                        return;
                    }
                    Item::New(selected, name) => {
                        let on = self.selected.as_ref() == Some(selected);
                        if row.select(on, &format!("New rule {name}")).clicked() {
                            *select = Some(Some(selected.clone()));
                        }
                        row.skip();
                        two_lines(row, name, "New, not applied yet", true);
                        return;
                    }
                    Item::Assignment(i, rule) => (
                        Selected::Assignment(rule.id.clone()),
                        *i,
                        model.assignment_rules.len(),
                        &rule.name,
                        assignment_words(model, rule),
                        self.assignment.is_dirty(&rule.id),
                    ),
                    Item::Allocation(_, at, rule) => (
                        Selected::Allocation(rule.id.clone()),
                        *at,
                        model
                            .allocation_rules
                            .iter()
                            .filter(|r| r.tier == rule.tier)
                            .count(),
                        &rule.name,
                        allocation_words(model, rule),
                        self.allocation.is_dirty(&rule.id),
                    ),
                };
                let on = self.selected.as_ref() == Some(&selected);
                if row.select(on, &format!("Rule {name}")).clicked() {
                    *select = Some((!on).then_some(selected));
                }
                let moved = row.cell(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.add_sized([18.0, 20.0], Label::new((at + 1).to_string()));
                    let up = step(ui, true, at > 0, &format!("Move {name} up"));
                    let down = step(ui, false, at + 1 < siblings, &format!("Move {name} down"));
                    if up {
                        Some(true)
                    } else {
                        down.then_some(false)
                    }
                });
                if let Some(up) = moved {
                    act = Some(Action::Apply(vec![shift(model, &items[i], up)]));
                }
                two_lines(row, name, &words, dirty);
                let Some(results) = &results else { return };
                let (claimed, stopped) = match &items[i] {
                    Item::Assignment(_, rule) => assignment_figures(results, &rule.id),
                    Item::Allocation(_, _, rule) => allocation_figures(results, &rule.id),
                    _ => return,
                };
                let look = Look::plain(decimals);
                row.money(look, claimed.round(decimals), claimed);
                if !narrow {
                    let moved = claimed - stopped;
                    row.money(look, moved.round(decimals), moved);
                }
                row.money(look.stopped(), stopped.round(decimals), stopped);
            });
        if let Some(action) = act {
            cx.act(action);
        }
    }

    fn form(&mut self, ui: &mut Ui, cx: &mut Cx, model: &Model) {
        let selected = self.selected.clone().expect("checked by the caller");
        ScrollArea::vertical()
            .id_salt(match &selected {
                Selected::Assignment(id) => ("assignment", id.clone()),
                Selected::Allocation(id) => ("allocation", id.clone()),
            })
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 10.0);
                match &selected {
                    Selected::Assignment(id) => self.assignment_form(ui, cx, model, id),
                    Selected::Allocation(id) => self.allocation_form(ui, cx, model, id),
                }
            });
    }

    fn assignment_form(&mut self, ui: &mut Ui, cx: &mut Cx, model: &Model, id: &Id) {
        let current = model.assignment_rules.iter().find(|r| r.id == *id);
        let Some(draft) = self.assignment.open(id, current) else {
            return;
        };
        let dirty = draft.is_dirty();
        let is_new = draft.loaded.is_none();
        let original = draft.loaded.clone();
        let rule = &mut draft.now;
        form_title(ui, &rule.name, is_new, dirty);
        field(ui, "Rule name", &mut rule.name, 300.0);
        section(ui, "Which ledger lines");
        condition(ui, model, &mut rule.when);
        if rule.when.0.is_empty() {
            weak(ui, "Without clauses it takes every line that reaches it.");
        }
        section(ui, "Where they go");
        placement(ui, model, &mut rule.to);
        section(ui, "When it applies");
        validity(ui, &mut rule.valid);

        section(ui, "What it takes in this selection");
        let now = rule.clone();
        if let Some(results) = cx.results.filter(|_| cx.fresh) {
            let key = (results.key.clone(), now.clone());
            self.trial.request(ui.ctx(), &key, || {
                let (results, rule) = (results.clone(), now.clone());
                move || trial(&results, &rule)
            });
            match self.trial.latest() {
                Some(claim) => {
                    let text = format!(
                        "{}, {} {}",
                        plural(claim.lines, "line", "lines"),
                        grouped(claim.amount, model.settings.decimals),
                        model.settings.currency
                    );
                    ui.add_enabled_ui(self.trial.is_current(&key), |ui| {
                        ui.label(bold(text));
                    });
                    weak(ui, "Lines that an earlier rule takes are not counted.");
                }
                None => {
                    weak(ui, "Counting…");
                }
            }
        }
        ui.add_space(14.0);
        let remove = Command::RemoveAssignmentRule { id: id.clone() };
        match buttons(ui, dirty, true, is_new) {
            Some(Press::Apply) => {
                let position = is_new.then(|| place_for_new(model, &now));
                cx.apply(Command::PutAssignmentRule {
                    rule: now,
                    position: position.flatten(),
                });
            }
            Some(Press::Revert) => match original {
                Some(rule) => self.assignment.open(id, current).expect("open").now = rule,
                None => self.assignment.discard(id),
            },
            Some(Press::Remove) => {
                self.assignment.discard(id);
                cx.apply(remove);
            }
            None => {}
        }
    }

    fn allocation_form(&mut self, ui: &mut Ui, cx: &mut Cx, model: &Model, id: &Id) {
        let current = model.allocation_rules.iter().find(|r| r.id == *id);
        let Some(draft) = self.allocation.open(id, current) else {
            return;
        };
        let dirty = draft.is_dirty();
        let is_new = draft.loaded.is_none();
        let original = draft.loaded.clone();
        let rule = &mut draft.now;
        form_title(ui, &rule.name, is_new, dirty);
        field(ui, "Rule name", &mut rule.name, 300.0);
        let tiers: Vec<(Id, String)> = model
            .tiers
            .iter()
            .map(|t| (t.id.clone(), t.name.clone()))
            .collect();
        section(ui, "From");
        captioned(ui, "Tier", |ui| {
            choose(ui, "Tier of the sources", &mut rule.tier, &tiers, 200.0);
        });
        selection(ui, "Sources", model, &rule.tier, &mut rule.sources);
        let members =
            |tier: &str, s: &Selection| (cx.stage, cx.view.clone(), tier.into(), s.clone());
        matches(
            ui,
            "Sources",
            self.sources.get(members(&rule.tier, &rule.sources), || {
                names(model, &rule.tier, &rule.sources)
            }),
        );

        section(ui, "To");
        let at = model.tier_index(&rule.tier).unwrap_or(0);
        let next = model.tiers.get(at + 1);
        let next_name = next.map_or("Next tier (there is none)".into(), |t| t.name.clone());
        let here = model.tiers.get(at).map_or("", |t| &t.name);
        ui.radio_value(&mut rule.reach, Reach::NextTier, next_name);
        ui.radio_value(
            &mut rule.reach,
            Reach::Peers,
            format!("Peers, other {}", here.to_lowercase()),
        );
        let target = match rule.reach {
            Reach::Peers => rule.tier.clone(),
            Reach::NextTier => next.map_or(String::new(), |t| t.id.clone()),
        };
        section(ui, "How it is divided");
        method(ui, model, &target, &mut rule.method);
        if let Method::Driver { targets, .. } = &rule.method {
            matches(
                ui,
                "Targets",
                self.targets
                    .get(members(&target, targets), || names(model, &target, targets)),
            );
        }
        section(ui, "When it applies");
        validity(ui, &mut rule.valid);
        let now = rule.clone();
        if !is_new && let Some(results) = cx.results.cloned() {
            done(ui, cx, &results, id);
        }
        ui.add_space(14.0);
        match buttons(ui, dirty, true, is_new) {
            Some(Press::Apply) => cx.apply(Command::PutAllocationRule {
                rule: now,
                position: None,
            }),
            Some(Press::Revert) => match original {
                Some(rule) => self.allocation.open(id, current).expect("open").now = rule,
                None => self.allocation.discard(id),
            },
            Some(Press::Remove) => {
                self.allocation.discard(id);
                cx.apply(Command::RemoveAllocationRule { id: id.clone() });
            }
            None => {}
        }
        ui.add_space(20.0);
    }
}

// ---- parts of the list -----------------------------------------------------------------------

fn two_lines(row: &mut crate::widgets::Row, name: &str, words: &str, dirty: bool) {
    let p = row.palette();
    row.cell(|ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            let title = if dirty {
                format!("{name} (edited)")
            } else {
                name.to_string()
            };
            ui.add(Label::new(bold(title)).truncate());
            ui.add(Label::new(RichText::new(words).color(p.weak)).truncate());
        });
    });
}

pub fn step(ui: &mut Ui, up: bool, enabled: bool, name: &str) -> bool {
    let p = palette(ui);
    let button = Button::new("")
        .min_size(vec2(18.0, 20.0))
        .frame_when_inactive(false);
    let response = ui.add_enabled(enabled, button).accessible_name(name);
    if enabled {
        let c = response.rect.center();
        let s = if up { -1.0 } else { 1.0 };
        ui.painter().add(egui::Shape::line(
            vec![
                c + vec2(-3.5, -1.8 * s),
                c + vec2(0.0, 1.8 * s),
                c + vec2(3.5, -1.8 * s),
            ],
            egui::Stroke::new(1.5, p.ink),
        ));
    }
    response.on_hover_text(name).clicked()
}

/// Moves a rule past its neighbour. Allocation rules of other tiers in between do not count.
fn shift(model: &Model, item: &Item, up: bool) -> Command {
    match item {
        Item::Assignment(i, rule) => Command::PutAssignmentRule {
            rule: (*rule).clone(),
            position: Some(if up { i - 1 } else { i + 1 }),
        },
        Item::Allocation(i, _, rule) => {
            let same = |r: &&AllocationRule| r.tier == rule.tier;
            let list = &model.allocation_rules;
            let to = if up {
                list[..*i].iter().rposition(|r| same(&r))
            } else {
                list[i + 1..]
                    .iter()
                    .position(|r| same(&r))
                    .map(|n| i + 1 + n)
            };
            Command::PutAllocationRule {
                rule: (*rule).clone(),
                position: Some(to.unwrap_or(*i)),
            }
        }
        Item::Head { .. } | Item::New(..) => unreachable!("only rules have arrows"),
    }
}

/// Claimed and unallocated.
fn assignment_figures(results: &Results, id: &str) -> (Decimal, Decimal) {
    let claimed = results.claims.get(id).map_or(Decimal::ZERO, |c| c.amount);
    let stopped = results
        .unallocated
        .iter()
        .filter(|u| u.object.is_none() && u.rule.as_deref() == Some(id))
        .map(|u| u.amount)
        .sum();
    (claimed, stopped)
}

fn allocation_figures(results: &Results, id: &str) -> (Decimal, Decimal) {
    results
        .rules
        .get(id)
        .map_or((Decimal::ZERO, Decimal::ZERO), |r| {
            (r.moved + r.unallocated, r.unallocated)
        })
}

// ---- rules in words --------------------------------------------------------------------------

pub fn assignment_words(model: &Model, rule: &AssignmentRule) -> String {
    let lines = if rule.when.0.is_empty() {
        "Every other line".to_string()
    } else {
        format!("Lines where {}", condition_words(model, &rule.when))
    };
    let to = match &rule.to {
        Placement::Object(id) => {
            format!("→ {}", model.objects.get(id).map_or("…", |o| &o.name))
        }
        Placement::Follow(d) => format!(
            "→ the cost object their {} names",
            dimension_name(model, d).to_lowercase()
        ),
        Placement::Exclude => "stay out of the tiers".into(),
    };
    format!("{lines} {to}{}", valid_words(rule.valid))
}

pub fn allocation_words(model: &Model, rule: &AllocationRule) -> String {
    let from = selection_words(model, &rule.tier, &rule.sources);
    let at = model.tier_index(&rule.tier).unwrap_or(0);
    let target = match rule.reach {
        Reach::Peers => Some(&rule.tier),
        Reach::NextTier => model.tiers.get(at + 1).map(|t| &t.id),
    };
    let several = |list: &[Portion]| {
        let ids = list.iter().map(|p| p.object.clone()).collect();
        selection_words(model, target.map_or("", |t| t), &Selection::List(ids))
    };
    let how = match &rule.method {
        Method::Driver {
            metric,
            targets,
            matching,
        } => {
            let to = target.map_or("…".into(), |t| selection_words(model, t, targets));
            let metric = model
                .metrics
                .iter()
                .find(|m| m.id == *metric)
                .map_or("…".into(), |m| m.name.to_lowercase());
            let matching = matching.as_ref().map_or(String::new(), |d| {
                format!(", matching {}", dimension_name(model, d).to_lowercase())
            });
            format!("→ {} by {metric}{matching}", lower_first(&to))
        }
        Method::Shares(list) => {
            let total: Decimal = list.iter().map(|p| p.value).sum();
            format!("→ {} by fixed shares, {}%", several(list), exact(total))
        }
        Method::Amounts(list) => {
            let total: Decimal = list.iter().map(|p| p.value).sum();
            format!(
                "→ {} by fixed amounts, {}",
                several(list),
                exact_money(total)
            )
        }
        Method::Follow { dimension } => format!(
            "→ the cost object its {} names",
            dimension_name(model, dimension).to_lowercase()
        ),
        Method::Hold { percent } => format!("hold back {}%", exact(*percent)),
    };
    format!("{from} {how}{}", valid_words(rule.valid))
}

/// `All applications` inside a sentence.
fn lower_first(text: &str) -> String {
    if text.starts_with("All ") || text.starts_with("Everything ") {
        let mut chars = text.chars();
        let first = chars.next().map(|c| c.to_lowercase().to_string());
        first.unwrap_or_default() + chars.as_str()
    } else {
        text.into()
    }
}

fn valid_words(valid: Validity) -> String {
    match (valid.from, valid.to) {
        (None, None) => String::new(),
        (Some(a), None) => format!(", from {a}"),
        (None, Some(b)) => format!(", until {b}"),
        (Some(a), Some(b)) => format!(", {a} to {b}"),
    }
}

// ---- new rules -------------------------------------------------------------------------------

fn empty_assignment(model: &Model) -> AssignmentRule {
    let taken = |id: &str| model.assignment_rules.iter().any(|r| r.id == id);
    AssignmentRule {
        id: new_id("rule", taken),
        name: "New assignment rule".into(),
        when: Condition::default(),
        to: Placement::Object(String::new()),
        valid: Validity::default(),
    }
}

pub fn empty_allocation(model: &Model, tier: &str, sources: Selection) -> AllocationRule {
    let taken = |id: &str| model.allocation_rules.iter().any(|r| r.id == id);
    let name = match &sources {
        Selection::List(ids) if ids.len() == 1 => model
            .objects
            .get(&ids[0])
            .map_or("New allocation rule".into(), |o| o.name.clone()),
        _ => "New allocation rule".into(),
    };
    AllocationRule {
        id: new_id(&name, taken),
        name,
        tier: tier.into(),
        sources,
        reach: Reach::NextTier,
        method: Method::Driver {
            metric: model
                .metrics
                .iter()
                .find(|m| !m.pair)
                .or(model.metrics.first())
                .map_or(String::new(), |m| m.id.clone()),
            targets: Selection::All,
            matching: None,
        },
        valid: Validity::default(),
    }
}

/// A rule that matches exactly the values of one line. The user takes away what is too narrow.
pub fn rule_from_line(model: &Model, lines: &Lines, at: usize) -> AssignmentRule {
    let when: Vec<Clause> = model
        .dimensions
        .iter()
        .filter_map(|d| {
            let value = lines.dimension(&d.id, at);
            (!value.is_empty()).then(|| Clause {
                dimension: d.id.clone(),
                test: Test::In(vec![value.into()]),
            })
        })
        .collect();
    let name = when
        .iter()
        .find_map(|c| match &c.test {
            Test::In(v) => v.first().cloned(),
            _ => None,
        })
        .unwrap_or("New assignment rule".into());
    let taken = |id: &str| model.assignment_rules.iter().any(|r| r.id == id);
    AssignmentRule {
        id: new_id(&name, taken),
        name,
        when: Condition(when),
        to: Placement::Object(String::new()),
        valid: Validity::default(),
    }
}

/// A rule without clauses takes everything, so a new one goes before the first of those.
fn place_for_new(model: &Model, rule: &AssignmentRule) -> Option<usize> {
    if rule.when.0.is_empty() {
        return None;
    }
    model
        .assignment_rules
        .iter()
        .position(|r| r.when.0.is_empty())
}

/// What the rule would decide if it were applied as it stands in the form.
fn trial(results: &Results, rule: &AssignmentRule) -> Claim {
    let mut out = Claim::default();
    for run in &results.runs {
        let mut rules = run.model.assignment_rules.clone();
        let at = match rules.iter().position(|r| r.id == rule.id) {
            Some(at) => {
                rules[at] = rule.clone();
                at
            }
            None => {
                let at = place_for_new(&run.model, rule).unwrap_or(rules.len());
                rules.insert(at, rule.clone());
                at
            }
        };
        let claim = claims(run, &rules)[at];
        out.lines += claim.lines;
        out.amount += claim.amount;
    }
    out
}

// ---- parts of the forms ----------------------------------------------------------------------

fn form_title(ui: &mut Ui, name: &str, is_new: bool, dirty: bool) {
    ui.add(Label::new(RichText::new(name).font(theme::display(18.0))).truncate());
    if is_new {
        weak(ui, "New. It does nothing until you apply it.");
    } else if dirty {
        weak(ui, "Edited. The figures change when you apply it.");
    }
    ui.add_space(4.0);
}

pub enum Press {
    Apply,
    Revert,
    Remove,
}

/// The buttons below a form. `ready` is false while something it needs is missing.
pub fn buttons(ui: &mut Ui, dirty: bool, ready: bool, is_new: bool) -> Option<Press> {
    let mut out = None;
    ui.horizontal(|ui| {
        if primary(ui, dirty && ready, "Apply").clicked() {
            out = Some(Press::Apply);
        }
        let back = if is_new { "Discard" } else { "Revert" };
        if ui.add_enabled(dirty, Button::new(back)).clicked() {
            out = Some(Press::Revert);
        }
        if !is_new && ui.button("Remove").clicked() {
            out = Some(Press::Remove);
        }
    });
    out
}

fn placement(ui: &mut Ui, model: &Model, to: &mut Placement) {
    let first = model.tiers.first().map_or("", |t| &t.id);
    let on_object = matches!(to, Placement::Object(_));
    if ui.radio(on_object, "To one cost object").clicked() && !on_object {
        *to = Placement::Object(String::new());
    }
    if let Placement::Object(id) = to {
        ui.indent("object", |ui| {
            pick_object(ui, "Cost object", model, first, id, 280.0);
        });
    }
    let follows = matches!(to, Placement::Follow(_));
    if ui
        .radio(follows, "To the cost object that a dimension names")
        .clicked()
        && !follows
    {
        let first = model.dimensions.first().map_or("", |d| &d.id);
        *to = Placement::Follow(first.into());
    }
    if let Placement::Follow(d) = to {
        ui.indent("follow", |ui| {
            choose(
                ui,
                "Dimension to follow",
                d,
                &dimension_options(model),
                200.0,
            );
            weak(ui, "Lines without a value go on to the next rule.");
        });
    }
    let excluded = matches!(to, Placement::Exclude);
    if ui
        .radio(excluded, "Nowhere: leave them out on purpose")
        .clicked()
    {
        *to = Placement::Exclude;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum MethodKind {
    Driver,
    Shares,
    Amounts,
    Follow,
    Hold,
}

fn method(ui: &mut Ui, model: &Model, target: &str, method: &mut Method) {
    let mut kind = match method {
        Method::Driver { .. } => MethodKind::Driver,
        Method::Shares(_) => MethodKind::Shares,
        Method::Amounts(_) => MethodKind::Amounts,
        Method::Follow { .. } => MethodKind::Follow,
        Method::Hold { .. } => MethodKind::Hold,
    };
    let kinds = [
        (MethodKind::Driver, "In proportion to a driver"),
        (MethodKind::Shares, "By fixed shares"),
        (MethodKind::Amounts, "By fixed amounts"),
        (MethodKind::Follow, "Following a dimension of the cost"),
        (MethodKind::Hold, "Held back on purpose"),
    ]
    .map(|(k, t)| (k, t.to_string()));
    let first_dimension = || {
        model
            .dimensions
            .first()
            .map_or(String::new(), |d| d.id.clone())
    };
    if choose(ui, "Method", &mut kind, &kinds, 240.0) {
        *method = match (kind, &*method) {
            // Shares and amounts name the same targets.
            (MethodKind::Shares, Method::Amounts(list)) => Method::Shares(list.clone()),
            (MethodKind::Amounts, Method::Shares(list)) => Method::Amounts(list.clone()),
            (MethodKind::Shares, _) => Method::Shares(vec![]),
            (MethodKind::Amounts, _) => Method::Amounts(vec![]),
            (MethodKind::Follow, _) => Method::Follow {
                dimension: first_dimension(),
            },
            (MethodKind::Hold, _) => Method::Hold {
                percent: Decimal::HUNDRED,
            },
            (MethodKind::Driver, _) => empty_allocation(model, "", Selection::All).method,
        };
    }
    match method {
        Method::Driver {
            metric,
            targets,
            matching,
        } => {
            let metrics: Vec<(Id, String)> = model
                .metrics
                .iter()
                .map(|m| {
                    let pair = if m.pair { " (by pair)" } else { "" };
                    (m.id.clone(), format!("{}{pair}", m.name))
                })
                .collect();
            let mut dimensions = vec![(None, "No matching".to_string())];
            dimensions.extend(
                dimension_options(model)
                    .into_iter()
                    .map(|(id, name)| (Some(id), format!("Same {}", name.to_lowercase()))),
            );
            ui.horizontal(|ui| {
                captioned(ui, "Driver", |ui| {
                    choose(ui, "Driver", metric, &metrics, 170.0);
                });
                captioned(ui, "Matching dimension", |ui| {
                    choose(ui, "Matching dimension", matching, &dimensions, 170.0);
                });
            });
            ui.add_space(4.0);
            captioned(ui, "Among", |ui| {
                selection(ui, "Targets", model, target, targets);
            });
        }
        Method::Shares(list) => {
            portions(ui, model, target, "%", list);
            weak(ui, "What they leave goes to the next rule.");
        }
        Method::Amounts(list) => {
            portions(ui, model, target, &model.settings.currency, list);
            weak(
                ui,
                "For each source and month. If less is available, nothing moves.",
            );
        }
        Method::Follow { dimension } => {
            choose(
                ui,
                "Dimension to follow",
                dimension,
                &dimension_options(model),
                200.0,
            );
            weak(
                ui,
                "Cost goes to the cost object its value names. Cost without a value goes on to \
                 the next rule.",
            );
        }
        Method::Hold { percent } => {
            ui.horizontal(|ui| {
                number(ui, "Percentage held back", percent, 90.0);
                weak(ui, "% stays unallocated, with this rule as the reason");
            });
        }
    }
}

fn names(model: &Model, tier: &str, selection: &Selection) -> Vec<String> {
    let members: HashSet<&str> = model
        .select(tier, selection)
        .into_iter()
        .map(|o| o.id.as_str())
        .collect();
    leaves(model, tier)
        .into_iter()
        .filter(|(id, _)| members.contains(id.as_str()))
        .map(|(_, name)| name)
        .collect()
}

/// The objects a selection picks right now.
fn matches(ui: &mut Ui, what: &str, names: &[String]) {
    let title = format!(
        "{what}: {}",
        plural(names.len(), "cost object now", "cost objects now")
    );
    egui::CollapsingHeader::new(title)
        .id_salt(what)
        .default_open(false)
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt((what, "members"))
                .max_height(132.0)
                .auto_shrink([false, true])
                .show_rows(ui, 18.0, names.len(), |ui, range| {
                    for name in &names[range] {
                        ui.add(Label::new(name).truncate());
                    }
                });
        });
}

/// What the rule did in the selection, and what it was missing.
fn done(ui: &mut Ui, cx: &mut Cx, results: &Results, id: &str) {
    let Some(figures) = results.rules.get(id) else {
        return;
    };
    let decimals = results.decimals();
    section(ui, "What it did in this selection");
    let stopped: Vec<&UnallocatedRow> = results
        .unallocated
        .iter()
        .filter(|u| u.object.is_some() && u.rule.as_deref() == Some(id))
        .collect();
    ui.label(format!(
        "Claimed {} {}, moved {}.",
        grouped(figures.moved + figures.unallocated, decimals),
        results.model.settings.currency,
        grouped(figures.moved, decimals)
    ));
    let p = palette(ui);
    for line in stopped.iter().take(4) {
        ui.horizontal(|ui| {
            ui.colored_label(p.stopped, grouped(line.amount, decimals));
            let text = format!("{} at {}", line.reason.label(), line.object_name);
            if link(ui, &text, &format!("Trace {text}")).clicked() {
                cx.trace(super::unallocated::target(line));
            }
        });
    }
    if stopped.len() > 4 {
        weak(ui, format!("and {} more in Unallocated", stopped.len() - 4));
    }
    for warning in warnings(results).iter().filter(|w| w.rule == id).take(4) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}: {}", warning.period, warning.text));
            if let Some(focus) = &warning.focus
                && link(ui, "Go to its drivers", "").clicked()
            {
                cx.act(Action::Drivers(focus.clone()));
            }
        });
    }
}

// ---- warnings --------------------------------------------------------------------------------

pub struct WarningLine {
    pub period: Period,
    pub rule: Id,
    pub rule_name: String,
    pub text: String,
    pub focus: Option<Focus>,
}

/// The engine's warnings in words.
pub fn warnings(results: &Results) -> Vec<WarningLine> {
    let mut out = Vec::new();
    for run in &results.runs {
        for w in &run.warnings {
            let rule = &run.model.allocation_rules[w.rule as usize];
            let source = w.object.map(|o| run.object_name(o));
            let at = source.map_or(String::new(), |s| format!(" at {s}"));
            let mut focus = None;
            let text = if w.missing.is_empty() {
                let detail = if w.detail.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", w.detail)
                };
                format!("{}{at}{detail}", w.reason.label())
            } else {
                if let Method::Driver { metric, .. } = &rule.method {
                    let id = |o: u32| run.objects[o as usize].id.clone();
                    focus = Some(Focus {
                        metric: metric.clone(),
                        source: w.object.map(id),
                        objects: Some(w.missing.iter().map(|o| id(*o)).collect()),
                    });
                }
                let names: Vec<&str> = w
                    .missing
                    .iter()
                    .take(3)
                    .map(|o| run.object_name(*o))
                    .collect();
                let more = match w.missing.len() {
                    n if n > 3 => format!(" and {} more", n - 3),
                    _ => String::new(),
                };
                format!(
                    "No driver value for {}{more}{at}: they receive nothing",
                    names.join(", ")
                )
            };
            out.push(WarningLine {
                period: run.key.period,
                rule: rule.id.clone(),
                rule_name: rule.name.clone(),
                text,
                focus,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, tier: &str) -> AllocationRule {
        let model = starter_model("Test", "EUR");
        AllocationRule {
            id: id.into(),
            ..empty_allocation(&model, tier, Selection::All)
        }
    }

    #[test]
    fn a_rule_moves_past_the_next_one_of_its_tier() {
        let mut model = starter_model("Test", "EUR");
        model.allocation_rules = vec![
            rule("a", "towers"),
            rule("x", "cost-items"),
            rule("b", "towers"),
        ];
        let order = |command: Command| {
            let mut doc = Document::new(model.clone());
            doc.apply(vec![command], "", "", None).unwrap();
            let rules = &doc.state().model.allocation_rules;
            rules.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
        };
        let item = |i: usize| Item::Allocation(i, 0, &model.allocation_rules[i]);
        assert_eq!(order(shift(&model, &item(0), false)), ["x", "b", "a"]);
        assert_eq!(order(shift(&model, &item(2), true)), ["b", "a", "x"]);
    }
}
