//! What every cost object holds, tier by tier, with its unit cost and categories.

use std::collections::{BTreeMap, BTreeSet};

use costcraft_core::*;
use egui::{Rect, Ui, pos2, vec2};

use crate::app::{Action, Cx};
use crate::files::Ask;
use crate::jobs::Memo;
use crate::results::{Results, Stage, View};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Sort, Table, bold, choose, empty, exact, grouped, num, page_title, percent, ratio,
    search, tabs, weak, wide,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Objects,
    Categories,
    Months,
}

#[derive(Default)]
pub struct ResultsPage {
    tier: Id,
    tab: Tab,
    filter: String,
    sort: Option<Sort>,
    metric: Option<Id>,
    taxonomy: Id,
    table: Memo<TableKey, Lines>,
    categories: Memo<(ResultsKey, Id, Id), Vec<CategoryLine>>,
    trend: Memo<(ResultsKey, Id), Trend>,
}

type ResultsKey = (Stage, View);
type TableKey = (ResultsKey, Id, String, Option<(usize, bool)>, Option<Id>);

/// The rows to show, as positions in the tier's table, and the quantities beside them.
struct Lines {
    order: Vec<usize>,
    quantity: Vec<Option<Decimal>>,
    /// Over real objects with a known quantity only.
    quantity_total: Decimal,
    cost_measured: Decimal,
}

struct CategoryLine {
    depth: usize,
    name: String,
    value: Decimal,
    shown: Decimal,
    objects: usize,
}

const NET: usize = 6;

impl ResultsPage {
    pub fn show_tier(&mut self, tier: Id) {
        self.tier = tier;
        self.tab = Tab::Objects;
        self.filter.clear();
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let results = cx.results.expect("checked by the shell").clone();
        let model = &results.model;
        if results.tier(&self.tier).is_none() {
            self.tier = model.tiers.last().map_or(String::new(), |t| t.id.clone());
        }
        page_title(
            ui,
            "Results",
            &format!(
                "{}, in {}. Click a figure to see where it comes from.",
                cx.view.period_label(),
                cx.currency()
            ),
        );
        let tiers: Vec<(usize, &str)> = results
            .tiers
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.name.as_str()))
            .collect();
        let Some(mut at) = model.tier_index(&self.tier) else {
            empty(ui, "The model has no tiers", "Add one on the Model page.");
            return;
        };
        tabs(ui, &mut at, &tiers);
        if results.tiers[at].id != self.tier {
            self.tier = results.tiers[at].id.clone();
            self.sort = None;
        }
        ui.horizontal_wrapped(|ui| {
            for (tab, name) in [
                (Tab::Objects, "Cost objects"),
                (Tab::Categories, "Categories"),
                (Tab::Months, "Months"),
            ] {
                ui.selectable_value(&mut self.tab, tab, name);
            }
            ui.add_space(12.0);
            if self.tab == Tab::Objects {
                search(ui, "Filter by name", &mut self.filter, 170.0);
                let mut metrics = vec![(None, "No unit cost".to_string())];
                metrics.extend(
                    model
                        .metrics
                        .iter()
                        .filter(|m| !m.pair)
                        .map(|m| (Some(m.id.clone()), format!("Cost per {}", singular(m)))),
                );
                choose(ui, "Unit cost", &mut self.metric, &metrics, 170.0);
            }
            if self.tab == Tab::Categories {
                let list: Vec<(Id, String)> = model
                    .taxonomies
                    .iter()
                    .map(|t| (t.id.clone(), t.name.clone()))
                    .collect();
                if !list.iter().any(|(id, _)| *id == self.taxonomy) {
                    self.taxonomy = list.first().map_or(String::new(), |(id, _)| id.clone());
                }
                choose(ui, "Taxonomy", &mut self.taxonomy, &list, 200.0);
            }
            ui.add_space(12.0);
            if ui.button("Export to Excel…").clicked() {
                cx.act(Action::Ask(Ask::ExportXlsx));
            }
            if ui.button("Export to CSV…").clicked() {
                cx.act(Action::Ask(Ask::ExportCsv));
            }
        });
        ui.add_space(4.0);
        match self.tab {
            Tab::Objects => self.objects(ui, cx, &results, at),
            Tab::Categories => self.by_category(ui, &results, at),
            Tab::Months => {
                let tier = &self.tier;
                let trend = self.trend.get((results.key.clone(), tier.clone()), || {
                    trend(&results, tier, 200)
                });
                trend_table(ui, cx, trend, results.decimals());
            }
        }
    }

    fn objects(&mut self, ui: &mut Ui, cx: &mut Cx, results: &Results, at: usize) {
        let tier = &results.tiers[at];
        let decimals = results.decimals();
        let last = at + 1 == results.tiers.len();
        let key: TableKey = (
            results.key.clone(),
            tier.id.clone(),
            self.filter.clone(),
            self.sort.map(|s| (s.by, s.descending)),
            self.metric.clone(),
        );
        let (filter, sort, metric) = (&self.filter, self.sort, self.metric.as_ref());
        let lines = self
            .table
            .get(key, || lines(cx.state, results, at, filter, sort, metric));
        if tier.rows.is_empty() {
            empty(
                ui,
                &format!("No cost objects in {}", tier.name),
                "Add them on the Model page, or import them from a file.",
            );
            return;
        }
        let measured = self
            .metric
            .as_ref()
            .and_then(|id| results.model.metrics.iter().find(|m| m.id == *id));
        // Peers matter to few tiers: without any, their columns would only be dashes.
        let peers = !tier.total.from_peers.is_zero()
            || tier.rows.iter().any(|r| !r.cost.from_peers.is_zero());
        let mut columns = vec![wide("Cost object", 190.0), num("Arrived", 112.0)];
        if peers {
            columns.push(num("From peers", 104.0));
            columns.push(num("To peers", 104.0));
        }
        columns.push(num(if last { "Unallocated" } else { "Passed on" }, 112.0));
        if !last {
            columns.push(num("Unallocated", 104.0));
        }
        columns.push(num(if last { "Cost" } else { "Net" }, 112.0));
        columns.push(num("Share", 64.0));
        if let Some(m) = measured {
            columns.push(num(m.name.clone(), 90.0));
            columns.push(num(format!("Per {}", singular(m)), 104.0));
        }
        let plain = Look::plain(decimals);
        let mut traced = None;
        let mut edit = None;
        // The table knows columns by position; the sort is kept by meaning.
        let meaning = meanings(peers, last, measured.is_some());
        let mut shown_sort = self.sort.and_then(|s| {
            let by = meaning.iter().position(|m| *m == s.by)?;
            Some(Sort { by, ..s })
        });
        Table::new("objects", columns)
            .sort(&mut shown_sort)
            .with_total()
            .show(ui, lines.order.len(), |row, i| {
                let Some(r) = lines.order.get(i).copied() else {
                    let look = plain.strong(true);
                    let t = &tier.total;
                    row.text(bold(if self.filter.is_empty() {
                        "Tier total".to_string()
                    } else {
                        "Tier total, unfiltered".to_string()
                    }));
                    row.money(look, t.arrived, t.arrived);
                    if peers {
                        row.money(look, t.from_peers, t.from_peers);
                        row.money(look, t.to_peers, t.to_peers);
                    }
                    if !last {
                        row.money(look, t.passed_on, t.passed_on);
                    }
                    row.money(look.stopped(), t.unallocated, t.unallocated);
                    row.money(look, tier.total_net, tier.total_net);
                    row.text(bold(percent(tier.total_net, tier.total_net)));
                    if measured.is_some() {
                        row.text(bold(exact(lines.quantity_total)));
                        let unit = Decimal::ONE.mul_div(lines.cost_measured, lines.quantity_total);
                        row.text(bold(unit.map_or("–".into(), |u| grouped(u, decimals))))
                            .on_hover_text("Over the cost objects whose quantity is known");
                    }
                    return;
                };
                let (line, shown) = (&tier.rows[r], &tier.shown[r]);
                let look = plain.strong(line.is_parent);
                let depth = if self.filter.is_empty() && self.sort.is_none() {
                    line.depth
                } else {
                    0
                };
                let mut name = line.name.clone();
                if line.pass_through {
                    name.push_str(" (pass-through)");
                }
                row.cell(|ui| {
                    ui.add_space(depth as f32 * 16.0);
                    let text = if line.is_parent {
                        bold(&name)
                    } else {
                        egui::RichText::new(&name)
                    };
                    let button = egui::Button::new(text)
                        .frame(false)
                        .truncate()
                        .min_size(vec2(0.0, 18.0));
                    if ui
                        .add(button)
                        .accessible_name(format!("Edit {name}"))
                        .on_hover_text(format!("{name}\nClick to open it on the Model page"))
                        .clicked()
                    {
                        edit = Some(line.id.clone());
                    }
                });
                let c = &line.cost;
                let mut figure = |row: &mut crate::widgets::Row,
                                  look,
                                  shown,
                                  value,
                                  what: &str,
                                  target: fn(Id) -> TraceTarget| {
                    if row.figure(look, shown, value, &format!("{what} of {}", line.name)) {
                        traced = Some(target(line.id.clone()));
                    }
                };
                figure(
                    row,
                    look,
                    shown.arrived,
                    c.arrived,
                    "arrived",
                    TraceTarget::Arrived,
                );
                if peers {
                    row.money(look, shown.from_peers, c.from_peers);
                    row.money(look, shown.to_peers, c.to_peers);
                }
                if !last {
                    row.money(look, shown.passed_on, c.passed_on);
                }
                row.money(look.stopped(), shown.unallocated, c.unallocated);
                figure(row, look, tier.net[r], c.net(), "cost", TraceTarget::Object);
                row.weak(percent(c.net(), tier.total_net));
                if measured.is_some() {
                    match lines.quantity[i] {
                        None if line.pass_through => {
                            row.weak("–").on_hover_text(
                                "Pass-through objects are left out of quantities and averages",
                            );
                            row.weak("–");
                        }
                        None => {
                            row.weak("unknown");
                            row.weak("–");
                        }
                        Some(q) => {
                            row.text(exact(q));
                            match Decimal::ONE.mul_div(c.net(), q) {
                                Some(u) => row.money(look, u.round(decimals), u),
                                None => {
                                    row.weak("–");
                                }
                            }
                        }
                    }
                }
            });
        self.sort = shown_sort.map(|s| Sort {
            by: meaning[s.by],
            ..s
        });
        if let Some(target) = traced {
            cx.trace(target);
        }
        if let Some(id) = edit {
            cx.act(Action::EditObject(id));
        }
    }

    fn by_category(&mut self, ui: &mut Ui, results: &Results, at: usize) {
        let Some(taxonomy) = results
            .model
            .taxonomies
            .iter()
            .find(|t| t.id == self.taxonomy)
        else {
            empty(
                ui,
                "The model has no taxonomy",
                "Import one from the Ledger page, or add one on the Model page.",
            );
            return;
        };
        let decimals = results.decimals();
        let key = (
            results.key.clone(),
            results.tiers[at].id.clone(),
            self.taxonomy.clone(),
        );
        let lines = self
            .categories
            .get(key, || category_lines(results, at, taxonomy));
        let total: Decimal = results.tiers[at].total_net;
        weak(
            ui,
            "A taxonomy labels cost objects; it does not move cost. Objects without a category \
             are listed as such.",
        );
        let p = palette(ui);
        Table::new(
            "categories",
            vec![
                wide("Category", 240.0),
                num("Cost objects", 100.0),
                num("Cost", 130.0),
                num("Share", 70.0),
                wide("", 140.0),
            ],
        )
        .with_total()
        .show(ui, lines.len(), |row, i| {
            let look = Look::plain(decimals);
            let Some(line) = lines.get(i) else {
                row.text(bold("Total"));
                row.skip();
                row.money(look.strong(true), total, total);
                return;
            };
            let name = if line.depth == 0 {
                bold(&line.name)
            } else {
                egui::RichText::new(&line.name)
            };
            row.indented(line.depth, name);
            row.weak(crate::widgets::count(line.objects));
            row.money(look.strong(line.depth == 0), line.shown, line.value);
            row.weak(percent(line.value, total));
            let color = if line.depth == 0 { p.accent } else { p.band };
            row.bar(line.value, total, color);
        });
    }
}

/// What each column holds: positions differ with the columns that are shown.
fn meanings(peers: bool, last: bool, measured: bool) -> Vec<usize> {
    let mut out = vec![0, 1];
    if peers {
        out.extend([2, 3]);
    }
    if !last {
        out.push(4);
    }
    out.extend([5, NET, NET]);
    if measured {
        out.extend([7, 8]);
    }
    out
}

fn singular(metric: &Metric) -> String {
    let unit = if metric.unit.is_empty() {
        metric.name.to_lowercase()
    } else {
        metric.unit.clone()
    };
    match unit.as_str() {
        "people" => "person".into(),
        u if u.ends_with("ss") => unit,
        u => u.strip_suffix('s').unwrap_or(u).into(),
    }
}

fn lines(
    state: &State,
    results: &Results,
    at: usize,
    filter: &str,
    sort: Option<Sort>,
    metric: Option<&Id>,
) -> Lines {
    let tier = &results.tiers[at];
    let wanted = fold(filter);
    // Users of three months are not three times the users: a range shows its last month.
    let last = results.runs.last();
    let table = metric.zip(last).and_then(|(metric, run)| {
        state.metrics.get(&MetricKey {
            metric: metric.clone(),
            version: run.key.version.clone(),
            period: run.key.period,
        })
    });
    let of = |i: usize| -> Option<Decimal> {
        let row = &tier.rows[i];
        // An object that left the tier has no part in its unit cost.
        let is_here = |id: &Id| {
            let object = last.and_then(|run| run.model.objects.get(id));
            object.is_some_and(|o| o.tier == tier.id)
        };
        if row.pass_through {
            return None;
        }
        if !row.is_parent {
            let table = table.filter(|_| is_here(&row.id))?;
            return table.get(&(row.id.clone(), None)).copied();
        }
        let below = tier.rows[i + 1..]
            .iter()
            .take_while(|r| r.depth > row.depth)
            .filter(|r| !r.is_parent && !r.pass_through && is_here(&r.id))
            .filter_map(|r| table?.get(&(r.id.clone(), None)));
        let known: Vec<Decimal> = below.copied().collect();
        (!known.is_empty()).then(|| known.into_iter().sum())
    };
    let unit = |i: usize| of(i).and_then(|q| Decimal::ONE.mul_div(tier.rows[i].cost.net(), q));
    let mut order: Vec<usize> = (0..tier.rows.len())
        .filter(|i| wanted.is_empty() || fold(&tier.rows[*i].name).contains(&wanted))
        // A flat, sorted list of parents and children would count cost twice for the eye.
        .filter(|i| sort.is_none() || !tier.rows[*i].is_parent)
        .collect();
    if let Some(s) = sort {
        let cost = |i: &usize| &tier.rows[*i].cost;
        match s.by {
            0 => order.sort_by_key(|i| fold(&tier.rows[*i].name)),
            1 => order.sort_by_key(|i| cost(i).arrived),
            2 => order.sort_by_key(|i| cost(i).from_peers),
            3 => order.sort_by_key(|i| cost(i).to_peers),
            4 => order.sort_by_key(|i| cost(i).passed_on),
            5 => order.sort_by_key(|i| cost(i).unallocated),
            7 => order.sort_by_key(|i| of(*i)),
            8 => order.sort_by_key(|i| unit(*i)),
            _ => order.sort_by_key(|i| cost(i).net()),
        }
        if s.descending {
            order.reverse();
        }
    }
    let mut quantity_total = Decimal::ZERO;
    let mut cost_measured = Decimal::ZERO;
    for (i, row) in tier.rows.iter().enumerate() {
        if !row.is_parent
            && let Some(q) = of(i)
        {
            quantity_total += q;
            cost_measured += row.cost.net();
        }
    }
    Lines {
        quantity: order.iter().map(|i| of(*i)).collect(),
        order,
        quantity_total,
        cost_measured,
    }
}

fn category_lines(results: &Results, at: usize, taxonomy: &Taxonomy) -> Vec<CategoryLine> {
    let mut cost: BTreeMap<Option<&str>, (Decimal, usize)> = BTreeMap::new();
    let known: BTreeSet<&str> = taxonomy.categories.iter().map(|c| c.id.as_str()).collect();
    for row in results.tiers[at].rows.iter().filter(|r| !r.is_parent) {
        let category = results
            .model
            .objects
            .get(&row.id)
            .and_then(|o| o.categories.get(&taxonomy.id))
            .map(String::as_str)
            .filter(|c| known.contains(c));
        let entry = cost.entry(category).or_default();
        entry.0 += row.cost.net();
        entry.1 += 1;
    }
    fn walk<'a>(
        parent: Option<&str>,
        depth: usize,
        taxonomy: &'a Taxonomy,
        cost: &BTreeMap<Option<&str>, (Decimal, usize)>,
        out: &mut Vec<(usize, &'a str, Decimal, usize)>,
    ) -> (Decimal, usize) {
        let mut sum = (Decimal::ZERO, 0);
        for c in taxonomy
            .categories
            .iter()
            .filter(|c| c.parent.as_deref() == parent)
        {
            let at = out.len();
            out.push((depth, &c.name, Decimal::ZERO, 0));
            let below = walk(Some(&c.id), depth + 1, taxonomy, cost, out);
            let own = cost.get(&Some(c.id.as_str())).copied().unwrap_or_default();
            let all = (below.0 + own.0, below.1 + own.1);
            (out[at].2, out[at].3) = all;
            sum = (sum.0 + all.0, sum.1 + all.1);
        }
        sum
    }
    let mut list = Vec::new();
    walk(None, 0, taxonomy, &cost, &mut list);
    if let Some((value, objects)) = cost.get(&None) {
        list.push((0, "No category", *value, *objects));
    }
    let tree: Vec<(usize, Decimal)> = list.iter().map(|l| (l.0, l.2)).collect();
    let (_, shown) = deliver_tree(&tree, results.decimals());
    list.into_iter()
        .zip(shown)
        .filter(|((.., objects), _)| *objects > 0)
        .map(|((depth, name, value, objects), shown)| CategoryLine {
            depth,
            name: name.into(),
            value,
            shown,
            objects,
        })
        .collect()
}

/// Cost of the largest objects of a tier, month by month.
struct Trend {
    months: Vec<Period>,
    rows: Vec<TrendRow>,
    largest: Decimal,
}

struct TrendRow {
    id: Option<Id>,
    name: String,
    values: Vec<Decimal>,
}

/// `most` objects by size over all months, then the rest together, then what never arrived.
fn trend(results: &Results, tier: &str, most: usize) -> Trend {
    let months: Vec<Period> = results.runs.iter().map(|r| r.key.period).collect();
    let costs: Vec<_> = results
        .runs
        .iter()
        .map(|r| tier_costs(&[r], tier))
        .collect();
    let mut sums: BTreeMap<&Id, Decimal> = BTreeMap::new();
    for (id, cost) in costs.iter().flatten() {
        *sums.entry(id).or_default() += cost.net();
    }
    let mut ids: Vec<(&Id, Decimal)> = sums.into_iter().collect();
    ids.sort_by_key(|(id, net)| (std::cmp::Reverse(net.abs()), *id));
    // A line for "1 other" would be longer than the object itself.
    let keep = if ids.len() == most + 1 {
        most + 1
    } else {
        most
    };
    let rest = ids.split_off(ids.len().min(keep));
    let net = |month: usize, id: &Id| costs[month].get(id).map_or(Decimal::ZERO, ObjectCost::net);
    let mut exact: Vec<(Option<Id>, String, Vec<Decimal>)> = ids
        .iter()
        .map(|(id, _)| {
            let values = (0..months.len()).map(|m| net(m, id)).collect();
            (
                Some((*id).clone()),
                results.object_name(id).to_string(),
                values,
            )
        })
        .collect();
    if !rest.is_empty() {
        let values = (0..months.len())
            .map(|m| rest.iter().map(|(id, _)| net(m, id)).sum())
            .collect();
        exact.push((None, format!("{} others", rest.len()), values));
    }
    let mut rows: Vec<TrendRow> = exact
        .iter()
        .map(|(id, name, _)| TrendRow {
            id: id.clone(),
            name: name.clone(),
            values: vec![],
        })
        .collect();
    for month in 0..months.len() {
        let column: Vec<Decimal> = exact.iter().map(|(.., v)| v[month]).collect();
        let (_, shown) = deliver(&column, results.decimals());
        for (row, value) in rows.iter_mut().zip(shown) {
            row.values.push(value);
        }
    }
    let largest = rows
        .iter()
        .flat_map(|r| &r.values)
        .map(|v| v.abs())
        .max()
        .unwrap_or(Decimal::ZERO);
    Trend {
        months,
        rows,
        largest,
    }
}

/// Months as columns; a bar under each figure on one scale for the whole table.
fn trend_table(ui: &mut Ui, cx: &mut Cx, trend: &Trend, decimals: u8) {
    let mut columns = vec![wide("Cost object", 180.0)];
    columns.extend(trend.months.iter().map(|m| num(m.to_string(), 122.0)));
    let rows = &trend.rows;
    let p = palette(ui);
    let mut traced = None;
    Table::new("trend", columns)
        .row_height(30.0)
        .with_total()
        .show(ui, rows.len(), |row, i| {
            let Some(line) = rows.get(i) else {
                row.text(bold("Arrived in the tier"));
                for month in 0..trend.months.len() {
                    let sum: Decimal = rows.iter().map(|r| r.values[month]).sum();
                    row.money(Look::plain(decimals).strong(true), sum, sum);
                }
                return;
            };
            match &line.id {
                Some(id) => {
                    if row.link(&line.name, &format!("Trace {}", line.name)) {
                        traced = Some(id.clone());
                    }
                }
                None => {
                    row.weak(&line.name);
                }
            }
            for value in &line.values {
                row.cell(|ui| {
                    let rect = ui.max_rect();
                    let width = rect.width() * ratio(*value, trend.largest);
                    let y = rect.bottom() - 5.0;
                    let bar = Rect::from_min_max(
                        pos2(rect.right() - width, y),
                        pos2(rect.right(), y + 3.0),
                    );
                    ui.painter().rect_filled(bar, 0.0, p.accent);
                    let text = grouped(*value, decimals);
                    ui.painter().text(
                        pos2(rect.right(), rect.top() + 12.0),
                        egui::Align2::RIGHT_CENTER,
                        text,
                        theme::body(),
                        p.ink,
                    );
                });
            }
        });
    if let Some(id) = traced {
        cx.trace(TraceTarget::Object(id));
    }
}
