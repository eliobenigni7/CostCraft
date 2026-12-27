//! Does it add up, what stands out, and how it moves over time.

use std::collections::BTreeMap;

use costcraft_core::*;
use egui::{Rect, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2};

use crate::app::{Action, Cx, Page};
use crate::jobs::Memo;
use crate::results::{Results, Stage, View, rest_shown};
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, bold, col, exact, grouped, hatch, headline, link, num, page_title, percent,
    plural, ratio, section, weak, wide,
};

#[derive(Default)]
pub struct Overview {
    tables: Memo<(Stage, View), Tables>,
}

/// The figures of the page as delivered.
struct Tables {
    tiers: Vec<TierLine>,
    trend: Trend,
}

struct TierLine {
    id: Option<Id>,
    name: String,
    arrived: Decimal,
    pass_through: Decimal,
    stopped: Decimal,
    /// Ledger total of closed periods whose model had no such tier.
    without: Decimal,
    charges: Decimal,
    credits: Decimal,
    total: Decimal,
    exact: TierRow,
}

/// Cost of the largest objects of the last tier, month by month.
pub struct Trend {
    pub months: Vec<Period>,
    pub rows: Vec<TrendRow>,
    pub largest: Decimal,
}

pub struct TrendRow {
    pub id: Option<Id>,
    pub name: String,
    pub values: Vec<Decimal>,
}

impl Overview {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let results = cx.results.expect("checked by the shell").clone();
        let tables = self.tables.get(results.key.clone(), || build(&results));
        let currency = cx.currency().to_string();
        page_title(
            ui,
            &cx.model().settings.name,
            &format!("{}, in {currency}", cx.view.period_label()),
        );
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                figures(ui, &results);
                section(ui, "Every tier accounts for the whole ledger");
                reconciliation(ui, cx, tables, results.decimals());
                if !results.unallocated.is_empty() {
                    section(ui, "Largest unallocated cost");
                    largest_stops(ui, cx, &results);
                }
                if tables.trend.months.len() > 1 {
                    let tier = results.model.tiers.last().map_or("", |t| &t.name);
                    section(ui, &format!("{tier} by month"));
                    trend_table(ui, cx, &tables.trend, results.decimals(), f32::INFINITY);
                }
                warnings(ui, cx, &results);
                ui.add_space(16.0);
            });
    }
}

fn build(results: &Results) -> Tables {
    let decimals = results.decimals();
    let tiers = results
        .reconciliation
        .iter()
        .map(|row| {
            let total = row.arrived + row.unallocated_before + row.without_tier;
            let credits = row.credits.round(decimals);
            TierLine {
                id: row.tier.clone(),
                name: row.name.clone(),
                arrived: row.arrived.round(decimals),
                pass_through: row.pass_through.round(decimals),
                stopped: rest_shown(total, &[row.arrived, row.without_tier], decimals),
                without: row.without_tier.round(decimals),
                charges: rest_shown(row.arrived, &[row.credits], decimals),
                credits,
                total: total.round(decimals),
                exact: row.clone(),
            }
        })
        .collect();
    let last = results.model.tiers.last().map_or("", |t| &t.id);
    Tables {
        tiers,
        trend: trend(results, last, 10),
    }
}

/// `most` objects by size over all months, then the rest together, then what never arrived.
pub fn trend(results: &Results, tier: &str, most: usize) -> Trend {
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
pub fn trend_table(ui: &mut Ui, cx: &mut Cx, trend: &Trend, decimals: u8, height: f32) {
    let mut columns = vec![wide("Cost object", 180.0)];
    columns.extend(trend.months.iter().map(|m| num(m.to_string(), 122.0)));
    let rows = &trend.rows;
    let p = palette(ui);
    let mut traced = None;
    Table::new("trend", columns)
        .row_height(30.0)
        .max_height(height)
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

/// Words about closed periods whose model did not have what is now the last tier.
pub fn without_last_tier(results: &Results) -> String {
    match results.reconciliation.last() {
        Some(row) if !row.without_tier.is_zero() => format!(
            ". {} of the ledger total is in closed periods without the tier {}",
            grouped(row.without_tier, results.decimals()),
            row.name
        ),
        _ => String::new(),
    }
}

/// A line of figures that answers the first questions.
fn figures(ui: &mut Ui, results: &Results) {
    let p = palette(ui);
    let decimals = results.decimals();
    let ledger = &results.reconciliation[0];
    let credits = ledger.credits.round(decimals);
    let charges = rest_shown(results.total, &[ledger.credits], decimals);
    let total = credits + charges;
    let reached = results.total - results.stopped;
    let lines: usize = results
        .runs
        .iter()
        .flat_map(|r| &r.batches)
        .map(|b| b.cells.len())
        .sum();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 36.0;
        let figure = |ui: &mut Ui, name: &str, (shown, value), note: String, stopped: bool| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(name).color(p.weak));
                ui.label(
                    RichText::new(headline(shown, decimals))
                        .font(theme::display(23.0))
                        .color(if stopped { p.stopped } else { p.ink }),
                )
                .on_hover_text(format!("Exactly {}", exact(value)));
                ui.label(RichText::new(note).font(theme::small()).color(p.weak));
            });
        };
        figure(
            ui,
            "Ledger total",
            (total, results.total),
            plural(lines, "ledger line", "ledger lines"),
            false,
        );
        figure(
            ui,
            "Reached the last tier",
            (total - results.stopped_shown, reached),
            format!("{} of the ledger", percent(reached, results.total)),
            false,
        );
        figure(
            ui,
            "Unallocated",
            (results.stopped_shown, results.stopped),
            format!("{} of the ledger", percent(results.stopped, results.total)),
            !results.stopped.is_zero(),
        );
        figure(
            ui,
            "Charges",
            (charges, ledger.charges),
            "before credits".into(),
            false,
        );
        figure(
            ui,
            "Credits",
            (credits, ledger.credits),
            format!(
                "{} of charges",
                percent(ledger.credits.abs(), ledger.charges)
            ),
            false,
        );
    });
}

fn reconciliation(ui: &mut Ui, cx: &mut Cx, tables: &Tables, decimals: u8) {
    legend(ui);
    let mut go = None;
    let without = tables.tiers.iter().any(|t| !t.exact.without_tier.is_zero());
    let mut columns = vec![
        col("Tier", 130.0),
        wide("", 160.0),
        num("Arrived", 116.0),
        num("of which pass-through", 134.0),
        num("Unallocated before", 124.0),
        num("Ledger total", 116.0),
        num("Charges", 116.0),
        num("Credits", 104.0),
    ];
    if without {
        columns.insert(5, num("Periods without this tier", 150.0));
    }
    Table::new("reconciliation", columns).row_height(30.0).show(
        ui,
        tables.tiers.len(),
        |row, i| {
            let line = &tables.tiers[i];
            match &line.id {
                Some(id) => {
                    if row.link(&line.name, &format!("Open tier {}", line.name)) {
                        go = Some(Action::TierTable(id.clone()));
                    }
                }
                None => {
                    row.text(bold(&line.name));
                }
            }
            row.cell(|ui| tier_bar(ui, line));
            let plain = Look::plain(decimals);
            row.money(plain, line.arrived, line.exact.arrived);
            row.money(plain, line.pass_through, line.exact.pass_through);
            let stopped = line.exact.unallocated_before;
            row.money(plain.stopped(), line.stopped, stopped);
            let apart = line.exact.without_tier;
            if without {
                row.money(plain, line.without, apart);
            }
            let total = line.exact.arrived + stopped + apart;
            row.money(plain.strong(true), line.total, total);
            row.money(plain, line.charges, line.exact.charges);
            row.money(plain, line.credits, line.exact.credits);
        },
    );
    if let Some(action) = go {
        cx.act(action);
    }
}

/// The whole ledger as one length: what arrived, what crossed on pass-through objects and what
/// stopped before.
fn tier_bar(ui: &mut Ui, line: &TierLine) {
    let p = palette(ui);
    let rect = ui.max_rect();
    let bar = Rect::from_center_size(rect.center(), vec2(rect.width(), 14.0));
    let whole = line.exact.arrived + line.exact.unallocated_before + line.exact.without_tier;
    let width = |v: Decimal| bar.width() * ratio(v, whole);
    let mut stopped = width(line.exact.unallocated_before);
    if !line.exact.unallocated_before.is_zero() {
        stopped = stopped.max(2.0);
    }
    let crossed = width(line.exact.pass_through);
    let painter = ui.painter();
    // Cost of periods without this tier is neither: the bar stays open at its end.
    painter.rect_stroke(bar, 0.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
    let end = bar.right() - width(line.exact.without_tier);
    let cut = end - stopped;
    let part = |from: f32, to: f32| {
        Rect::from_min_max(pos2(from, bar.top()), pos2(to.max(from), bar.bottom()))
    };
    let gap = |x: f32| if x > 0.0 { 2.0 } else { 0.0 };
    let real = cut - gap(stopped) - crossed;
    painter.rect_filled(part(bar.left(), real - gap(crossed)), 0.0, p.accent);
    if crossed > 0.0 {
        let pass = part(real, cut - gap(stopped));
        hatch(ui, pass, p.accent);
        ui.painter().rect_stroke(
            pass,
            0.0,
            Stroke::new(1.0, p.accent),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().rect_filled(part(cut, end), 0.0, p.stopped);
    let response = ui.interact(bar, ui.scope_id().with("bar"), Sense::hover());
    let words = format!(
        "{}: {} arrived, {} of it on pass-through objects, {} stopped before",
        line.name,
        percent(line.exact.arrived, whole),
        percent(line.exact.pass_through, whole),
        percent(line.exact.unallocated_before, whole)
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Image, true, &words));
    response.on_hover_text(words);
}

fn legend(ui: &mut Ui) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        let item = |ui: &mut Ui, name: &str, draw: &dyn Fn(&Ui, Rect)| {
            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 12.0), Sense::hover());
            draw(ui, rect);
            ui.label(RichText::new(name).color(p.weak));
            ui.add_space(8.0);
        };
        item(ui, "Arrived on the tier's own objects", &|ui, r| {
            ui.painter().rect_filled(r, 0.0, p.accent);
        });
        item(ui, "Crossed on pass-through objects", &|ui, r| {
            hatch(ui, r, p.accent);
            ui.painter()
                .rect_stroke(r, 0.0, Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
        });
        item(ui, "Unallocated before the tier", &|ui, r| {
            ui.painter().rect_filled(r, 0.0, p.stopped);
        });
    });
}

fn largest_stops(ui: &mut Ui, cx: &mut Cx, results: &Results) {
    let decimals = results.decimals();
    let shown = results.unallocated.len().min(5);
    let mut traced = None;
    Table::new(
        "largest stops",
        vec![
            col("Reason", 200.0),
            col("Stopped at", 200.0),
            wide("What to look at", 160.0),
            num("Amount", 120.0),
        ],
    )
    .show(ui, shown, |row, i| {
        let line = &results.unallocated[i];
        row.text(line.reason.label());
        row.text(&line.object_name);
        row.weak(super::unallocated::cause(line));
        let name = format!("{} at {}", line.reason.label(), line.object_name);
        if row.figure(
            Look::plain(decimals).stopped(),
            results.stops_shown[i],
            line.amount,
            &name,
        ) {
            traced = Some(super::unallocated::target(line));
        }
    });
    if let Some(target) = traced {
        cx.trace(target);
    }
    ui.add_space(4.0);
    let all = format!("See all {}", results.unallocated.len());
    if results.unallocated.len() > shown && link(ui, &all, "").clicked() {
        cx.act(Action::Go(Page::Unallocated));
    }
}

fn warnings(ui: &mut Ui, cx: &mut Cx, results: &Results) {
    let list = super::rules::warnings(results);
    if list.is_empty() {
        return;
    }
    section(ui, "Worth knowing");
    weak(
        ui,
        "These did not stop any cost, but they shape how it was divided.",
    );
    let mut open = None;
    let several = results.runs.len() > 1;
    Table::new(
        "warnings",
        vec![col("Rule", 240.0), wide("What happened", 260.0)],
    )
    .max_height(260.0)
    .show(ui, list.len(), |row, i| {
        let warning = &list[i];
        if row.link(
            &warning.rule_name,
            &format!("Open rule {}", warning.rule_name),
        ) {
            open = Some(warning.rule.clone());
        }
        let text = if several {
            format!("{}: {}", warning.period, warning.text)
        } else {
            warning.text.clone()
        };
        row.text(text);
    });
    if let Some(id) = open {
        cx.act(Action::EditAllocation(id));
    }
}
