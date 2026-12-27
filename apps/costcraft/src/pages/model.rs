//! What the model is made of: cost objects first, then everything they refer to.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use costcraft_core::*;
use egui::{Button, Label, RichText, ScrollArea, TextEdit, Ui};

use super::rules::{Press, buttons, step};
use crate::app::{Action, Cx};
use crate::editors::{Drafts, new_id, pick};
use crate::import::Kind;
use crate::jobs::Memo;
use crate::results::Stage;
use crate::theme::{self, palette};
use crate::widgets::{
    Table, bold, captioned, choose, col, count, empty, exact, field, grouped, input, link, num,
    page_title, plural, primary, read_number, search, section, split, tabs, weak, wide,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Objects,
    Tiers,
    Dimensions,
    Metrics,
    Taxonomies,
    Versions,
    Rates,
    Sources,
    Settings,
}

const TABS: [(Tab, &str); 9] = [
    (Tab::Objects, "Cost objects"),
    (Tab::Tiers, "Tiers"),
    (Tab::Dimensions, "Dimensions"),
    (Tab::Metrics, "Metrics"),
    (Tab::Taxonomies, "Taxonomies"),
    (Tab::Versions, "Versions"),
    (Tab::Rates, "Exchange rates"),
    (Tab::Sources, "Sources"),
    (Tab::Settings, "Settings"),
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

type ListKey = (Stage, Option<Id>, Id, String);

#[derive(Default)]
pub struct ModelPage {
    tab: Tab,
    tier: Id,
    filter: String,
    selected: Option<Id>,
    objects: Drafts<CostObject>,
    list: Memo<ListKey, Vec<Listed>>,
    /// The list should scroll to the selected object, once.
    reveal: bool,
    settings: Option<Settings>,
    taxonomy: Id,
    /// The name typed for a new item, and for a metric its unit and kind.
    adding: String,
    unit: String,
    pair: bool,
}

struct Listed {
    id: Id,
    name: String,
    depth: usize,
    is_parent: bool,
    pass_through: bool,
}

impl ModelPage {
    pub fn pending(&self) -> usize {
        self.objects.dirty()
    }

    pub fn edit_object(&mut self, state: &State, id: &Id) {
        self.tab = Tab::Objects;
        self.filter.clear();
        if let Some(object) = state.model.objects.get(id) {
            self.tier = object.tier.clone();
        }
        self.selected = Some(id.clone());
        self.reveal = true;
    }

    pub fn new_object(&mut self, object: CostObject) {
        self.tab = Tab::Objects;
        self.tier = object.tier.clone();
        self.selected = Some(object.id.clone());
        self.objects.add(object.id.clone(), object);
    }

    pub fn show_rates(&mut self) {
        self.tab = Tab::Rates;
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Model", "");
        let before = self.tab;
        tabs(ui, &mut self.tab, &TABS);
        if before != self.tab {
            self.adding.clear();
        }
        super::closed_note(ui, cx);
        if self.tab == Tab::Objects {
            return self.cost_objects(ui, cx);
        }
        ScrollArea::vertical()
            .id_salt(self.tab as u8)
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Objects => unreachable!("handled above"),
                Tab::Tiers => self.tiers(ui, cx),
                Tab::Dimensions => self.dimensions(ui, cx),
                Tab::Metrics => self.metrics(ui, cx),
                Tab::Taxonomies => self.taxonomies(ui, cx),
                Tab::Versions => self.versions(ui, cx),
                Tab::Rates => rates(ui, cx),
                Tab::Sources => sources(ui, cx),
                Tab::Settings => self.settings(ui, cx),
            });
    }

    // ---- cost objects --------------------------------------------------------------------------

    fn cost_objects(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let model = cx.state.model.clone();
        if model.tiers.is_empty() {
            empty(
                ui,
                "The model has no tiers",
                "Cost objects belong to a tier. Add the first one under Tiers.",
            );
            return;
        }
        if model.tier_index(&self.tier).is_none() {
            self.tier = model.tiers[0].id.clone();
        }
        if let Some(id) = &self.selected
            && self.objects.open(id, model.objects.get(id)).is_none()
        {
            self.selected = None;
        }
        if self.selected.is_none() {
            self.object_list(ui, cx, &model);
        } else if ui.available_width() < 760.0 {
            if ui.button("Back to all cost objects").clicked() {
                self.selected = None;
            } else {
                self.object_form(ui, cx, &model);
            }
        } else {
            let both = RefCell::new((self, cx));
            split(
                ui,
                380.0,
                |ui| {
                    let (page, cx) = &mut *both.borrow_mut();
                    page.object_list(ui, cx, &model);
                },
                |ui| {
                    let (page, cx) = &mut *both.borrow_mut();
                    if page.selected.is_some() {
                        page.object_form(ui, cx, &model);
                    }
                },
            );
        }
    }

    fn object_list(&mut self, ui: &mut Ui, cx: &mut Cx, model: &Model) {
        ui.horizontal_wrapped(|ui| {
            let tiers: Vec<(Id, String)> = model
                .tiers
                .iter()
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect();
            choose(ui, "Tier", &mut self.tier, &tiers, 150.0);
            search(ui, "Filter by name or alias", &mut self.filter, 170.0);
            if ui.button("New cost object").clicked() {
                let id = new_id("new", |id| {
                    model.objects.contains_key(id) || self.objects.is_dirty(id)
                });
                cx.act(Action::NewObject(CostObject {
                    id,
                    tier: self.tier.clone(),
                    ..Default::default()
                }));
            }
            if ui.button("Import…").clicked() {
                cx.act(Action::Import(Kind::Objects));
            }
        });
        ui.add_space(4.0);
        let key = (
            cx.stage,
            cx.view.scenario.clone(),
            self.tier.clone(),
            self.filter.clone(),
        );
        let (tier, filter) = (&self.tier, &self.filter);
        let list = self.list.get(key, || listed(model, tier, filter));
        let new: Vec<(Id, String)> = self
            .objects
            .new_items()
            .filter(|o| o.tier == *tier)
            .map(|o| (o.id.clone(), o.name.clone()))
            .collect();
        if list.is_empty() && new.is_empty() {
            empty(
                ui,
                "No cost objects here",
                "Add one, import a list, or let a ledger tell you: values that name nothing yet \
                 show up on the Unallocated page.",
            );
            return;
        }
        let at = self.selected.as_ref().and_then(|id| {
            let i = list.iter().position(|l| l.id == *id)?;
            Some(i + new.len())
        });
        let scroll = at.filter(|_| std::mem::take(&mut self.reveal));
        let results = cx.results.cloned();
        let decimals = model.settings.decimals;
        let mut select = None;
        Table::new(
            "objects",
            vec![wide("Cost object", 200.0), num("Net cost", 120.0)],
        )
        .scroll_to(scroll)
        .show(ui, new.len() + list.len(), |row, i| {
            if let Some((id, name)) = new.get(i) {
                let on = self.selected.as_ref() == Some(id);
                let name = if name.is_empty() { "Unnamed" } else { name };
                if row.select(on, &format!("New cost object {name}")).clicked() {
                    select = Some(id.clone());
                }
                row.text(bold(format!("{name} (not applied yet)")));
                return;
            }
            let line = &list[i - new.len()];
            let on = self.selected.as_ref() == Some(&line.id);
            if row.select(on, &line.name).clicked() {
                select = Some(line.id.clone());
            }
            let mut name = line.name.clone();
            if line.pass_through {
                name.push_str(" (pass-through)");
            }
            if self.objects.is_dirty(&line.id) {
                name.push_str(" (edited)");
            }
            row.indented(
                line.depth,
                if line.is_parent {
                    bold(name)
                } else {
                    RichText::new(name)
                },
            );
            let cost = results.as_ref().and_then(|r| r.costs.get(&line.id));
            if let Some(cost) = cost {
                row.weak(grouped(cost.net(), decimals));
            }
        });
        if let Some(id) = select {
            let same = self.selected.as_ref() == Some(&id);
            self.selected = (!same).then_some(id);
        }
    }

    fn object_form(&mut self, ui: &mut Ui, cx: &mut Cx, model: &Model) {
        let key = self.selected.clone().expect("checked by the caller");
        let current = model.objects.get(&key);
        let Some(draft) = self.objects.open(&key, current) else {
            return;
        };
        let (dirty, is_new) = (draft.is_dirty(), draft.loaded.is_none());
        let original = draft.loaded.clone();
        let object = &mut draft.now;
        let mut press = None;
        ScrollArea::vertical()
            .id_salt(("object", &key))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 10.0);
                let title = if object.name.is_empty() {
                    "New cost object"
                } else {
                    &object.name
                };
                ui.add(Label::new(RichText::new(title).font(theme::display(18.0))).truncate());
                object_fields(ui, model, object, is_new);
                let taken = is_new && model.objects.contains_key(&object.id);
                if taken {
                    ui.colored_label(palette(ui).error, "This id is taken.");
                }
                ui.add_space(14.0);
                let ready = !taken && !object.name.trim().is_empty();
                press = buttons(ui, dirty, ready, is_new);
                ui.add_space(20.0);
            });
        let now = object.clone();
        match press {
            Some(Press::Apply) => {
                if is_new && now.id != key {
                    self.objects.discard(&key);
                    self.objects.add(now.id.clone(), now.clone());
                    self.selected = Some(now.id.clone());
                }
                cx.apply(Command::PutObject { object: now });
            }
            Some(Press::Revert) => match original {
                Some(object) => self.objects.open(&key, current).expect("open").now = object,
                None => self.objects.discard(&key),
            },
            Some(Press::Remove) => {
                self.objects.discard(&key);
                cx.apply(Command::RemoveObject { id: key });
            }
            None => {}
        }
    }

    // ---- lists of names ------------------------------------------------------------------------

    fn tiers(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let model = cx.state.model.clone();
        weak(
            ui,
            "Cost enters the first tier from the ledger and moves on from each to the next.",
        );
        let last = model.tiers.len().saturating_sub(1);
        for (i, tier) in model.tiers.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized([20.0, theme::ROW], Label::new((i + 1).to_string()));
                let name = &tier.name;
                let mut to = None;
                if step(ui, true, i > 0, &format!("Move tier {name} up")) {
                    to = Some(i - 1);
                }
                if step(ui, false, i < last, &format!("Move tier {name} down")) {
                    to = Some(i + 1);
                }
                if to.is_some() {
                    cx.apply(Command::PutTier {
                        tier: tier.clone(),
                        position: to,
                    });
                }
                if let Some(name) = commit(ui, &format!("Name of tier {}", tier.id), name, 260.0) {
                    let id = tier.id.clone();
                    cx.apply(Command::PutTier {
                        tier: Tier { id, name },
                        position: None,
                    });
                }
                let n = model.objects.values().filter(|o| o.tier == tier.id).count();
                weak(ui, plural(n, "cost object", "cost objects"));
                if link(ui, "Remove", &format!("Remove tier {name}")).clicked() {
                    cx.apply(Command::RemoveTier {
                        id: tier.id.clone(),
                    });
                }
            });
        }
        if let Some(name) = self.add_name(ui, "New tier") {
            let id = new_id(&name, |id| model.tiers.iter().any(|t| t.id == id));
            cx.apply(Command::PutTier {
                tier: Tier { id, name },
                position: None,
            });
        }
    }

    fn dimensions(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let model = cx.state.model.clone();
        weak(
            ui,
            "Properties of ledger lines and cost objects that rules select by. They never hold \
             cost.",
        );
        for d in &model.dimensions {
            ui.horizontal(|ui| {
                let label = format!("Name of dimension {}", d.id);
                if let Some(name) = commit(ui, &label, &d.name, 260.0) {
                    let id = d.id.clone();
                    cx.apply(Command::PutDimension {
                        dimension: Dimension { id, name },
                    });
                }
                weak(ui, format!("id {}", d.id));
                if link(ui, "Remove", &format!("Remove dimension {}", d.name)).clicked() {
                    cx.apply(Command::RemoveDimension { id: d.id.clone() });
                }
            });
        }
        if let Some(name) = self.add_name(ui, "New dimension") {
            let id = new_id(&name, |id| model.dimensions.iter().any(|d| d.id == id));
            cx.apply(Command::PutDimension {
                dimension: Dimension { id, name },
            });
        }
    }

    fn metrics(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let model = cx.state.model.clone();
        weak(
            ui,
            "Quantities measured every period. A rule uses one of them as its driver. Their \
             values are on the Drivers page.",
        );
        for m in &model.metrics {
            ui.horizontal(|ui| {
                let label = format!("Name of metric {}", m.id);
                if let Some(name) = commit(ui, &label, &m.name, 220.0) {
                    let metric = Metric { name, ..m.clone() };
                    cx.apply(Command::PutMetric { metric });
                }
                weak(ui, "in");
                let label = format!("Unit of metric {}", m.id);
                if let Some(unit) = commit_or_empty(ui, &label, &m.unit, 110.0) {
                    let metric = Metric { unit, ..m.clone() };
                    cx.apply(Command::PutMetric { metric });
                }
                weak(
                    ui,
                    if m.pair {
                        "for a pair of cost objects"
                    } else {
                        "for one cost object"
                    },
                );
                if link(ui, "Values", &format!("Values of {}", m.name)).clicked() {
                    cx.act(Action::Drivers(super::drivers::Focus {
                        metric: m.id.clone(),
                        source: None,
                        objects: None,
                    }));
                }
                if link(ui, "Remove", &format!("Remove metric {}", m.name))
                    .on_hover_text("Also removes its values in open periods")
                    .clicked()
                {
                    cx.apply(Command::RemoveMetric { id: m.id.clone() });
                }
            });
        }
        section(ui, "New metric");
        ui.horizontal(|ui| {
            field(ui, "Name of the new metric", &mut self.adding, 220.0);
            field(ui, "Unit, such as users", &mut self.unit, 140.0);
        });
        ui.checkbox(
            &mut self.pair,
            "Measured between two cost objects, such as hours of a team on a project",
        );
        if primary(ui, !self.adding.trim().is_empty(), "Add metric").clicked() {
            let name = std::mem::take(&mut self.adding).trim().to_string();
            cx.apply(Command::PutMetric {
                metric: Metric {
                    id: new_id(&name, |id| model.metrics.iter().any(|m| m.id == id)),
                    name,
                    unit: std::mem::take(&mut self.unit).trim().into(),
                    pair: std::mem::take(&mut self.pair),
                },
            });
        }
    }

    fn versions(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let versions = cx.doc.state().versions.clone();
        weak(
            ui,
            "Sets of ledger lines and metrics that run through the same model, such as actuals \
             and a budget.",
        );
        for v in &versions {
            ui.horizontal(|ui| {
                let label = format!("Name of version {}", v.id);
                if let Some(name) = commit(ui, &label, &v.name, 260.0) {
                    let id = v.id.clone();
                    cx.apply(Command::PutVersion {
                        version: Version { id, name },
                    });
                }
                let periods = cx.doc.state().periods(&v.id).len();
                weak(ui, plural(periods, "period", "periods"));
                if link(ui, "Remove", &format!("Remove version {}", v.name)).clicked() {
                    cx.apply(Command::RemoveVersion { id: v.id.clone() });
                }
            });
        }
        if let Some(name) = self.add_name(ui, "New version") {
            let id = new_id(&name, |id| versions.iter().any(|v| v.id == id));
            cx.apply(Command::PutVersion {
                version: Version { id, name },
            });
        }
    }

    /// A field and a button to add an item by name.
    fn add_name(&mut self, ui: &mut Ui, title: &str) -> Option<String> {
        ui.add_space(12.0);
        let mut add = false;
        ui.horizontal(|ui| {
            let response = search(ui, title, &mut self.adding, 260.0);
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !self.adding.trim().is_empty();
            add = primary(ui, ready, "Add").clicked() || (enter && ready);
        });
        add.then(|| std::mem::take(&mut self.adding).trim().to_string())
    }

    // ---- taxonomies ----------------------------------------------------------------------------

    fn taxonomies(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let model = cx.state.model.clone();
        weak(
            ui,
            "Classifications that label cost objects, so that cost can be compared across \
             models. They do not move cost.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Import a taxonomy…").clicked() {
                cx.act(Action::Import(Kind::Taxonomy));
            }
            let starter = starter_taxonomy();
            if !model.taxonomies.iter().any(|t| t.id == starter.id)
                && ui.button("Add the CostCraft starter").clicked()
            {
                cx.apply(Command::PutTaxonomy { taxonomy: starter });
            }
        });
        let list: Vec<(Id, String)> = model
            .taxonomies
            .iter()
            .map(|t| (t.id.clone(), t.name.clone()))
            .collect();
        if !list.iter().any(|(id, _)| *id == self.taxonomy) {
            self.taxonomy = list.first().map_or(String::new(), |(id, _)| id.clone());
        }
        let Some(taxonomy) = model.taxonomies.iter().find(|t| t.id == self.taxonomy) else {
            return;
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            choose(ui, "Taxonomy", &mut self.taxonomy, &list, 240.0);
            weak(
                ui,
                format!(
                    "Edition {}, {} categories",
                    taxonomy.version,
                    count(taxonomy.categories.len())
                ),
            );
            if link(ui, "Remove", &format!("Remove taxonomy {}", taxonomy.name))
                .on_hover_text("Also removes its labels from cost objects")
                .clicked()
            {
                cx.apply(Command::RemoveTaxonomy {
                    id: taxonomy.id.clone(),
                });
            }
        });
        let change = |cx: &mut Cx, edit: &dyn Fn(&mut Vec<Category>)| {
            let mut taxonomy = taxonomy.clone();
            edit(&mut taxonomy.categories);
            cx.apply(Command::PutTaxonomy { taxonomy });
        };
        let depth = |c: &Category| {
            std::iter::successors(c.parent.as_deref(), |p| {
                let above = taxonomy.categories.iter().find(|c| c.id == *p)?;
                above.parent.as_deref()
            })
            .take(8)
            .count()
        };
        Table::new(
            "taxonomy",
            vec![wide("Category", 300.0), col("Id", 180.0), col("", 200.0)],
        )
        .row_height(28.0)
        .max_height((ui.available_height() - 60.0).max(200.0))
        .show(ui, taxonomy.categories.len(), |row, i| {
            let c = &taxonomy.categories[i];
            let new = row.cell(|ui| {
                ui.add_space(depth(c) as f32 * 20.0);
                commit(ui, &format!("Name of category {}", c.id), &c.name, 240.0)
            });
            if let Some(name) = new {
                change(cx, &|list| list[i].name.clone_from(&name));
            }
            row.weak(&c.id);
            row.cell(|ui| {
                if link(ui, "Add below", &format!("Add a category below {}", c.name)).clicked() {
                    change(cx, &|list| {
                        let taken = |id: &str| list.iter().any(|c| c.id == id);
                        let category = Category {
                            id: new_id(&format!("{} new", c.id), taken),
                            name: "New category".into(),
                            parent: Some(c.id.clone()),
                        };
                        list.insert(i + 1, category);
                    });
                }
                if link(ui, "Remove", &format!("Remove category {}", c.name)).clicked() {
                    change(cx, &|list| {
                        list.remove(i);
                    });
                }
            });
        });
        if let Some(name) = self.add_name(ui, "New top category") {
            change(cx, &|list| {
                list.push(Category {
                    id: new_id(&name, |id| list.iter().any(|c| c.id == id)),
                    name: name.clone(),
                    parent: None,
                });
            });
        }
    }

    // ---- settings ------------------------------------------------------------------------------

    fn settings(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let current = &cx.state.model.settings;
        let s = self.settings.get_or_insert_with(|| current.clone());
        field(ui, "Name of the model", &mut s.name, 300.0);
        let state = cx.doc.state();
        let used =
            !(state.batches.is_empty() && state.rates.is_empty() && state.closings.is_empty());
        ui.add_enabled_ui(!used, |ui| {
            field(ui, "Reporting currency", &mut s.currency, 80.0);
        });
        if used {
            s.currency.clone_from(&current.currency);
            weak(
                ui,
                "It cannot change now that the file holds ledger lines, rates or closed periods, \
                 which were entered against it.",
            );
        }
        captioned(ui, "Decimals shown", |ui| {
            let options = [0, 1, 2, 3, 4].map(|n: u8| (n, n.to_string()));
            choose(ui, "Decimals shown", &mut s.decimals, &options, 80.0);
        });
        weak(ui, "Calculations always keep twelve decimals.");
        captioned(ui, "The fiscal year starts in", |ui| {
            let options: Vec<(u8, String)> = (1..).zip(MONTHS.map(String::from)).collect();
            let start = &mut s.fiscal_year_start;
            choose(ui, "The fiscal year starts in", start, &options, 140.0);
        });
        ui.add_space(12.0);
        let dirty = s != current;
        let mut done = !dirty;
        ui.horizontal(|ui| {
            if primary(ui, dirty, "Apply").clicked() {
                cx.apply(Command::SetSettings {
                    settings: s.clone(),
                });
                done = true;
            }
            done |= ui.add_enabled(dirty, Button::new("Revert")).clicked();
        });
        if done {
            // Read again from the document, whatever became of it.
            self.settings = None;
        }
    }
}

fn object_fields(ui: &mut Ui, model: &Model, object: &mut CostObject, is_new: bool) {
    let before = object.name.clone();
    field(ui, "Name", &mut object.name, 300.0);
    if is_new {
        // The id follows the name until it is typed by hand.
        let taken = |id: &str| model.objects.contains_key(id);
        let follows = before.is_empty() || object.id == new_id(&before, taken);
        if before != object.name && follows {
            object.id = new_id(&object.name, taken);
        }
        field(ui, "Id", &mut object.id, 300.0)
            .on_hover_text("Files refer to a cost object by it. It never changes later.");
    } else {
        weak(ui, format!("Id {}", object.id));
    }
    let tiers: Vec<(Id, String)> = model
        .tiers
        .iter()
        .map(|t| (t.id.clone(), t.name.clone()))
        .collect();
    captioned(ui, "Tier", |ui| {
        if choose(
            ui,
            "Tier of the cost object",
            &mut object.tier,
            &tiers,
            200.0,
        ) {
            object.parent = None;
        }
    });
    captioned(ui, "Parent", |ui| {
        ui.horizontal(|ui| {
            let mut parent = object.parent.clone().unwrap_or_default();
            let shown = model
                .objects
                .get(&parent)
                .map_or(parent.clone(), |o| o.name.clone());
            let (tier, own) = (&object.tier, &object.id);
            let options = || {
                model
                    .objects
                    .values()
                    .filter(|o| o.tier == *tier && o.id != *own)
                    .map(|o| (o.id.clone(), o.name.clone()))
                    .collect()
            };
            if pick(ui, "Parent", &mut parent, &shown, 220.0, options) {
                object.parent = Some(parent);
            }
            if object.parent.is_some() && ui.button("None").clicked() {
                object.parent = None;
            }
        });
    });
    ui.add_space(4.0);
    ui.checkbox(&mut object.pass_through, "Pass-through");
    weak(
        ui,
        "It only carries cost to the next tier, and is left out of counts and averages.",
    );
    ui.add_space(4.0);
    captioned(ui, "Other names in the ledger, one on each line", |ui| {
        let id = ui.make_persistent_id(("aliases", &object.id));
        let kept: Option<String> = ui.data(|d| d.get_temp(id));
        let mut text = kept.unwrap_or_else(|| object.aliases.join("\n"));
        let response = ui
            .add(
                TextEdit::multiline(&mut text)
                    .desired_rows(2)
                    .desired_width(300.0)
                    .margin(egui::Margin::symmetric(7, 4)),
            )
            .accessible_name("Other names");
        if response.changed() {
            let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
            object.aliases = lines.map(Into::into).collect();
        }
        // An empty last line exists only while typing.
        if response.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, text));
        } else {
            ui.data_mut(|d| d.remove_temp::<String>(id));
        }
    });
    if !model.dimensions.is_empty() {
        section(ui, "Dimensions");
    }
    for d in &model.dimensions {
        let mut value = object.dimensions.get(&d.id).cloned().unwrap_or_default();
        ui.horizontal(|ui| {
            let color = palette(ui).weak;
            ui.allocate_ui_with_layout(
                egui::vec2(110.0, theme::ROW),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(110.0);
                    ui.add(Label::new(RichText::new(&d.name).color(color)).truncate());
                },
            );
            let label = format!("{} of the cost object", d.name);
            if input(ui, &label, &mut value, 180.0).changed() {
                if value.is_empty() {
                    object.dimensions.remove(&d.id);
                } else {
                    object.dimensions.insert(d.id.clone(), value);
                }
            }
        });
    }
    if !model.taxonomies.is_empty() {
        section(ui, "Categories");
    }
    for t in &model.taxonomies {
        let mut id = object.categories.get(&t.id).cloned().unwrap_or_default();
        let shown = t
            .categories
            .iter()
            .find(|c| c.id == id)
            .map_or(id.clone(), |c| c.name.clone());
        captioned(ui, &t.name, |ui| {
            ui.horizontal(|ui| {
                let name = format!("Category in {}", t.name);
                let options = || {
                    let names = t.categories.iter().map(|c| (c.id.clone(), c.name.clone()));
                    names.collect()
                };
                if pick(ui, &name, &mut id, &shown, 220.0, options) {
                    object.categories.insert(t.id.clone(), id);
                } else if object.categories.contains_key(&t.id)
                    && ui
                        .button("None")
                        .accessible_name(format!("No category in {}", t.name))
                        .clicked()
                {
                    object.categories.remove(&t.id);
                }
            });
        });
    }
}

/// Parents above their children; a flat list while a filter is typed.
fn listed(model: &Model, tier: &str, filter: &str) -> Vec<Listed> {
    let parents = model.parents();
    let line = |o: &CostObject, depth| Listed {
        id: o.id.clone(),
        name: o.name.clone(),
        depth,
        is_parent: parents.contains(o.id.as_str()),
        pass_through: o.pass_through,
    };
    let mut members: Vec<&CostObject> = model.objects.values().filter(|o| o.tier == tier).collect();
    members.sort_by_key(|o| fold(&o.name));
    let wanted = fold(filter);
    if !wanted.is_empty() {
        let hit = |o: &&&CostObject| o.names().any(|n| fold(n).contains(&wanted));
        return members.iter().filter(hit).map(|o| line(o, 0)).collect();
    }
    let mut children: BTreeMap<Option<&str>, Vec<&CostObject>> = BTreeMap::new();
    for o in members {
        children.entry(o.parent.as_deref()).or_default().push(o);
    }
    let mut out = Vec::new();
    // A stack, so the first name is pushed last.
    let mut todo: Vec<(&CostObject, usize)> = Vec::new();
    let (mut parent, mut depth) = (None, 0);
    loop {
        let list = children.remove(&parent).unwrap_or_default();
        todo.extend(list.into_iter().rev().map(|o| (o, depth)));
        let Some((o, at)) = todo.pop() else { break };
        out.push(line(o, at));
        (parent, depth) = (Some(o.id.as_str()), at + 1);
    }
    out
}

/// A text field that hands over its text when the user leaves it. Empty text is put back.
fn commit(ui: &mut Ui, name: &str, value: &str, width: f32) -> Option<String> {
    commit_or_empty(ui, name, value, width).filter(|t| !t.is_empty())
}

fn commit_or_empty(ui: &mut Ui, name: &str, value: &str, width: f32) -> Option<String> {
    let id = ui.make_persistent_id(("commit", name));
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let response = input(ui, name, &mut text, width);
    if response.lost_focus() {
        ui.data_mut(|d| d.remove_temp::<String>(id));
        let cancelled = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let text = text.trim();
        return (!cancelled && text != value).then(|| text.to_string());
    }
    if response.changed() {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    None
}

// ---- rates and sources -------------------------------------------------------------------------

fn rates(ui: &mut Ui, cx: &mut Cx) {
    let state = cx.state.clone();
    let version = &cx.view.version;
    let currency = cx.currency().to_string();
    let name = state
        .versions
        .iter()
        .find(|v| v.id == *version)
        .map_or(version.as_str(), |v| &v.name);
    weak(
        ui,
        format!(
            "How much {currency} one unit of another currency is worth, for each month of \
             {name}. Nothing is calculated with a rate that is missing."
        ),
    );
    // Currencies in use, and those with a rate that nothing needs any more.
    let mut needed: BTreeMap<(Period, String), usize> = BTreeMap::new();
    for batch in state.batches.iter().filter(|b| b.version == *version) {
        let column = &batch.lines.currencies;
        let mut counts = vec![0; column.values().len()];
        for code in column.codes() {
            counts[*code as usize] += 1;
        }
        for (code, n) in column.values().iter().zip(counts) {
            if *code != currency && n > 0 {
                *needed.entry((batch.period, code.clone())).or_default() += n;
            }
        }
    }
    for key in state.rates.keys().filter(|k| k.version == *version) {
        needed
            .entry((key.period, key.currency.clone()))
            .or_default();
    }
    if needed.is_empty() {
        empty(
            ui,
            "No rates needed",
            &format!("Every ledger line of this version is in {currency}."),
        );
        return;
    }
    let rows: Vec<((Period, String), usize)> = needed.into_iter().collect();
    Table::new(
        "rates",
        vec![
            col("Period", 90.0),
            col("Currency", 80.0),
            col(format!("{currency} for one"), 160.0),
            wide("", 200.0),
        ],
    )
    .row_height(28.0)
    .max_height(ui.available_height().max(300.0))
    .show(ui, rows.len(), |row, i| {
        let ((period, code), lines) = &rows[i];
        row.text(period.to_string());
        row.text(code);
        let key = RateKey {
            version: version.clone(),
            period: *period,
            currency: code.clone(),
        };
        let rate = state.rates.get(&key).copied();
        if state.is_closed(version, *period) {
            row.text(rate.map_or("–".into(), exact));
            row.weak("closed");
            return;
        }
        let new = row.cell(|ui| {
            let label = format!("Rate of {code} in {period}");
            let shown = rate.map_or(String::new(), exact);
            commit_or_empty(ui, &label, &shown, 130.0)
        });
        if let Some(text) = new {
            let rate = if text.is_empty() {
                Ok(None)
            } else {
                read_number(&text).map(Some)
            };
            match rate {
                Err(problem) => cx.act(Action::Refuse(problem)),
                Ok(rate) => cx.apply(Command::SetRate {
                    version: version.clone(),
                    period: *period,
                    currency: code.clone(),
                    rate,
                }),
            }
        }
        let use_of = plural(*lines, "ledger line", "ledger lines");
        if rate.is_none() {
            let color = row.palette().error;
            row.text(RichText::new(format!("Missing, needed by {use_of}")).color(color));
        } else {
            row.weak(format!("Used by {use_of}"));
        }
    });
}

fn sources(ui: &mut Ui, cx: &mut Cx) {
    let model = cx.state.model.clone();
    weak(
        ui,
        "How each source writes its files, remembered from earlier imports. The next file with \
         the same columns is read the same way.",
    );
    if model.import_profiles.is_empty() {
        empty(
            ui,
            "No sources yet",
            "The first import of a ledger or of metrics adds one.",
        );
        return;
    }
    let batches = &cx.doc.state().batches;
    let used: BTreeSet<&str> = batches.iter().map(|b| b.source.as_str()).collect();
    let mut removed = None;
    Table::new(
        "sources",
        vec![
            wide("Source", 200.0),
            col("Brings", 120.0),
            wide("Reads", 300.0),
            col("", 80.0),
        ],
    )
    .max_height(ui.available_height().max(300.0))
    .show(ui, model.import_profiles.len(), |row, i| {
        let source = &model.import_profiles[i];
        row.text(&source.id);
        let is_ledger = matches!(source.content, ImportContent::Ledger { .. });
        row.text(if is_ledger { "Ledger lines" } else { "Metrics" });
        let columns = crate::import::used_columns(&source.content).join(", ");
        row.weak(&columns).on_hover_text(&columns);
        if row.link("Remove", &format!("Remove source {}", source.id)) {
            removed = Some(source.id.clone());
        }
    });
    if let Some(id) = removed {
        if used.contains(id.as_str()) {
            cx.act(Action::Refuse(format!(
                "Imports in this file come from \"{id}\". Remove them first, or keep it."
            )));
        } else {
            cx.apply(Command::RemoveImportProfile { id });
        }
    }
}
