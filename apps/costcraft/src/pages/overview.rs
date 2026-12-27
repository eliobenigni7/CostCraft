//! Does it add up, what stands out, and how it moves over time.

use costcraft_core::*;
use egui::{Rect, RichText, ScrollArea, Sense, Stroke, Ui, pos2, vec2};

use crate::app::{Action, Cx, Page};
use crate::jobs::{Background, Memo};
use crate::results::{Results, RunCache, Stage, View, months, refs, rest_shown};
use crate::sheet::Sheet;
use crate::theme::{self, palette};
use crate::widgets::{
    Look, Table, act, bold, col, exact, fade, grouped, hatch, headline, link, num, page_title,
    percent, plural, ratio, section, weak, wide,
};

#[derive(Default)]
pub struct Overview {
    tiers: Memo<(Stage, View), Vec<TierLine>>,
    others: Background<(Stage, View), Vec<Other>>,
    trend: Sheet,
    movers: Sheet,
}

/// What the headline figures are held against.
struct Other {
    against: Against,
    /// Such as `Budget 2026` or `2026-01 to 2026-03`.
    name: String,
    total: Decimal,
    stopped: Decimal,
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

impl Overview {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let results = cx.results.expect("checked by the shell").clone();
        let currency = cx.currency().to_string();
        page_title(
            ui,
            &cx.model().settings.name,
            &format!("{}, in {currency}", cx.view.period_label()),
        );
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.figures(ui, cx, &results);
                self.charts(ui, cx);
                section(ui, "Every tier accounts for the whole ledger");
                let tiers = self.tiers.get(results.key.clone(), || tier_lines(&results));
                reconciliation(ui, cx, tiers, results.decimals());
                if !results.unallocated.is_empty() {
                    section(ui, "Largest unallocated cost");
                    largest_stops(ui, cx, &results);
                }
                warnings(ui, cx, &results);
                ui.add_space(16.0);
            });
    }

    /// The figures to open a meeting with, and how each stands to the months before and the plan.
    fn figures(&mut self, ui: &mut Ui, cx: &mut Cx, results: &Results) {
        let key = (cx.stage, cx.view.clone());
        self.others.request(ui.ctx(), &key, || {
            let (cache, state) = (cx.cache.clone(), cx.doc.state().clone());
            let (stage, view) = key.clone();
            move || others(&cache, stage, &state, &view)
        });
        // Old figures beside new ones would make up a change.
        let others = self
            .others
            .latest()
            .filter(|_| self.others.is_current(&results.key));
        let others = others.map_or(&[][..], Vec::as_slice);
        let p = palette(ui);
        let decimals = results.decimals();
        let total = results.total.round(decimals);
        let reached = results.total - results.stopped;
        let lines: usize = results
            .runs
            .iter()
            .flat_map(|r| &r.batches)
            .map(|b| b.cells.len())
            .sum();
        let last = results.model.tiers.last().cloned();
        let last = last.expect("a run has tiers");
        let first = &results.model.tiers[0].id;
        let of_object = || vec![Axis::Object];
        let of_ledger = match *first == last.id {
            true => of_object(),
            false => vec![Axis::Through(first.clone())],
        };
        let stopped_of = |o: &Other| rest_shown(o.total, &[o.total - o.stopped], decimals);
        let headlines = [
            Headline {
                name: "Ledger total".into(),
                note: plural(lines, "ledger line", "ledger lines"),
                shown: total,
                exact: results.total,
                before: &|o| o.total.round(decimals),
                rows: of_ledger,
                include: Include::Everything,
            },
            Headline {
                name: format!("Reached {}", last.name),
                note: format!("{} of the ledger", percent(reached, results.total)),
                shown: total - results.stopped_shown,
                exact: reached,
                before: &|o| o.total.round(decimals) - stopped_of(o),
                rows: of_object(),
                include: Include::Allocated,
            },
            Headline {
                name: "Unallocated".into(),
                note: format!("{} of the ledger", percent(results.stopped, results.total)),
                shown: results.stopped_shown,
                exact: results.stopped,
                before: &stopped_of,
                rows: vec![Axis::Reason],
                include: Include::Unallocated,
            },
        ];
        let mut ask = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 44.0;
            for h in headlines {
                let stopped = h.include == Include::Unallocated && !h.exact.is_zero();
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    ui.label(RichText::new(&h.name).color(p.weak));
                    ui.label(
                        RichText::new(headline(h.shown, decimals))
                            .font(theme::display(25.0))
                            .color(if stopped { p.stopped } else { p.ink }),
                    )
                    .on_hover_text(format!("Exactly {}", exact(h.exact)));
                    ui.label(RichText::new(&h.note).font(theme::small()).color(p.weak));
                    for other in others {
                        let words = change_words(h.shown, (h.before)(other), other, decimals);
                        let name = format!("{}: {words}", h.name);
                        let text = RichText::new(&words).color(p.accent);
                        if act(ui, text, &name)
                            .on_hover_text("Click to see where the change comes from")
                            .clicked()
                        {
                            ask = Some(change_report(
                                &last.id,
                                h.rows.clone(),
                                h.include,
                                other.against.clone(),
                            ));
                        }
                    }
                });
            }
        });
        if let Some(report) = ask {
            cx.act(Action::Question(Box::new(report), cx.view.clone()));
        }
    }

    /// How the last tier moved, and what moved most.
    fn charts(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = cx.doc.state();
        let standard = standard_reports(state);
        let find = |id: &str| standard.iter().find(|r| r.id == id).cloned();
        let mut pictures = vec![];
        let first = cx.view.to.plus(-11).unwrap_or(cx.view.to);
        let mut year = View {
            from: first.min(cx.view.from),
            ..cx.view.clone()
        };
        let known = months(state, &year);
        year.from = known.iter().copied().find(|m| *m >= first).unwrap_or(first);
        if let Some(report) = find("cost-by-month").filter(|_| year.from < year.to) {
            let title = format!("{}, {}", report.name, year.period_label());
            pictures.push((&mut self.trend, title, report, year));
        }
        let against = self
            .others
            .latest()
            .filter(|_| self.others.is_current(&(cx.stage, cx.view.clone())))
            .and_then(|o| o.first());
        if let Some(mut report) = find("what-changed")
            && let Some(other) = against
        {
            let since = match other.against {
                Against::Version(_) => "against",
                _ => "since",
            };
            let title = format!("What changed most {since} {}", other.name);
            report.against = Some(other.against.clone());
            pictures.push((&mut self.movers, title, report, cx.view.clone()));
        }
        if pictures.is_empty() {
            return;
        }
        let across = if ui.available_width() >= 860.0 { 2 } else { 1 };
        let mut ask = None;
        for line in pictures.chunks_mut(across) {
            ui.columns(across, |columns| {
                for (ui, (sheet, title, report, view)) in columns.iter_mut().zip(line) {
                    section(ui, title);
                    // Fewer than in the report: here it has to be read at a glance.
                    let mut short = report.clone();
                    short.name = title.clone();
                    short.analysis.top = Some(5);
                    let fresh = sheet.ask(ui, cx, view, &short);
                    if let Some(problem) = sheet.trouble() {
                        ui.colored_label(palette(ui).error, problem);
                        continue;
                    }
                    if sheet.answer(&short).is_none() {
                        ui.spinner();
                        ui.add_space(220.0);
                        continue;
                    }
                    ui.scope(|ui| {
                        fade(ui, ui.scope_id().with("fade"), !fresh);
                        ui.set_max_width(ui.available_width() - 12.0);
                        let drawn = sheet.chart(ui, &short, Sense::CLICK);
                        let mut open = drawn.is_some_and(|(response, _)| response.clicked());
                        let name = format!("Open report {}", report.name);
                        open |= link(ui, "Open as a report", &name).clicked();
                        if open {
                            ask = Some((report.clone(), view.clone()));
                        }
                    });
                }
            });
        }
        if let Some((report, view)) = ask {
            cx.act(Action::Question(Box::new(report), view));
        }
    }
}

struct Headline<'a> {
    name: String,
    note: String,
    shown: Decimal,
    exact: Decimal,
    /// The same figure on the other side, as shown.
    before: &'a dyn Fn(&Other) -> Decimal,
    /// What explains a change of it.
    rows: Vec<Axis>,
    include: Include,
}

/// The months before and the plan, each only when it has lines in all of its months: against
/// fewer months everything would look like growth.
fn others(cache: &RunCache, stage: Stage, state: &State, view: &View) -> Vec<Other> {
    let plan = state
        .versions
        .iter()
        .skip(1)
        .filter(|v| v.id != view.version)
        .map(|v| Against::Version(v.id.clone()));
    let read = |against: Against| {
        let sides = cache.sides(stage, state, view, Some(&against)).ok()?;
        let runs = refs(&sides.against);
        if runs.is_empty() || runs.iter().any(|r| r.batches.is_empty()) {
            return None;
        }
        let keys: Vec<RunKey> = runs.iter().map(|r| r.key.clone()).collect();
        let name = series_name(state, &keys);
        let (version, months) = name.rsplit_once(", ")?;
        Some(Other {
            name: match against {
                Against::Version(_) => version.into(),
                _ => months.into(),
            },
            against,
            total: ledger_total(&runs),
            stopped: unallocated_table(&runs).iter().map(|u| u.amount).sum(),
        })
    };
    let before = read(Against::PreviousPeriods);
    before
        .into_iter()
        .chain(plan.into_iter().find_map(read))
        .collect()
}

/// Such as `up 35,000.00 (1.5%) from 2026-02`: the direction is in words.
fn change_words(now: Decimal, before: Decimal, other: &Other, decimals: u8) -> String {
    let change = now - before;
    let plan = matches!(other.against, Against::Version(_));
    if change.is_zero() {
        return format!("the same as {}", other.name);
    }
    let part = match percent(change.abs(), before.abs()).as_str() {
        "–" => String::new(),
        part => format!(" ({part})"),
    };
    let amount = grouped(change.abs(), decimals);
    match (plan, change.is_negative()) {
        (false, false) => format!("up {amount}{part} from {}", other.name),
        (false, true) => format!("down {amount}{part} from {}", other.name),
        (true, false) => format!("{amount}{part} above {}", other.name),
        (true, true) => format!("{amount}{part} below {}", other.name),
    }
}

fn change_report(tier: &str, rows: Vec<Axis>, include: Include, against: Against) -> Report {
    let mut analysis = Analysis::new(tier, rows);
    analysis.include = include;
    analysis.sort = SortBy::Change;
    Report {
        against: Some(against),
        ..super::reports::asking(analysis)
    }
}

fn tier_lines(results: &Results) -> Vec<TierLine> {
    let decimals = results.decimals();
    results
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
        .collect()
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

fn reconciliation(ui: &mut Ui, cx: &mut Cx, tiers: &[TierLine], decimals: u8) {
    legend(ui);
    let mut go = None;
    let without = tiers.iter().any(|t| !t.exact.without_tier.is_zero());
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
    Table::new("reconciliation", columns)
        .row_height(30.0)
        .show(ui, tiers.len(), |row, i| {
            let line = &tiers[i];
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
        });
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
