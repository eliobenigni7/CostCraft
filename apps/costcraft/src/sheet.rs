//! A report as the pages show it: answered off the UI thread, then a chart and a table.

use std::collections::BTreeSet;
use std::sync::Arc;

use costcraft_core::*;
use costcraft_io as io;
use egui::accesskit::Role;
use egui::{Align2, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::app::Cx;
use crate::jobs::{Background, Memo};
use crate::results::{Stage, View};
use crate::theme::{paint, palette};
use crate::widgets::{Table, bold, grouped, num, weak, wide};

/// The question alone. How it is called and drawn changes no figure.
type Asked = (Stage, View, Report);

#[derive(Default)]
pub struct Sheet {
    found: Background<Asked, Result<Arc<Answer>, String>>,
    shown: Memo<(Asked, Report), Option<Arc<Answer>>>,
    scene: Memo<(Asked, Report, u32), Option<io::Scene>>,
    lines: Memo<(Asked, BTreeSet<Vec<Key>>), Lines>,
    current: bool,
}

/// What a figure offers, given its row and column. Without a row it is a total.
pub type Menu<'a> = dyn FnMut(&Response, &Answer, Option<usize>, Option<usize>) + 'a;

/// The rows of the table in sight, and how wide its columns are.
struct Lines {
    rows: Vec<usize>,
    widths: Vec<f32>,
}

fn question(report: &Report) -> Report {
    Report {
        id: String::new(),
        name: String::new(),
        note: String::new(),
        chart: Chart::default(),
        show: Show::default(),
        ..report.clone()
    }
}

impl Sheet {
    /// Asks for the answer. True once there is one for this very question, or a reason why not.
    pub fn ask(&mut self, ui: &Ui, cx: &Cx, view: &View, report: &Report) -> bool {
        let key: Asked = (cx.stage, view.clone(), question(report));
        self.found.request(ui.ctx(), &key, || {
            let (cache, state) = (cx.cache.clone(), cx.doc.state().clone());
            let (stage, view, report) = key.clone();
            move || cache.answer(stage, &state, &view, &report).map(Arc::new)
        });
        self.current = self.found.is_current(&key) || self.found.has_failed(&key);
        self.current
    }

    pub fn is_current(&self) -> bool {
        self.current
    }

    /// The newest answer, drawn as `report` asks. It may be to the question before.
    pub fn answer(&mut self, report: &Report) -> Option<Arc<Answer>> {
        let Some(Ok(answer)) = self.found.latest() else {
            return None;
        };
        let asked = self.found.latest_key()?.clone();
        let key = (asked, report.clone());
        let fresh = || {
            let mut answer = (**answer).clone();
            answer.report = Report {
                analysis: answer.report.analysis,
                against: answer.report.against,
                ..report.clone()
            };
            Some(Arc::new(answer))
        };
        self.shown.get(key, fresh).clone()
    }

    /// Says why there is no answer, or that it is on its way.
    pub fn trouble(&self) -> Option<&str> {
        match self.found.latest() {
            Some(Err(problem)) => Some(problem),
            None if self.current => Some("CostCraft met an internal error in this report."),
            _ => None,
        }
    }

    /// Draws the chart, if the report has one, and returns it with what is under the pointer.
    pub fn chart(
        &mut self,
        ui: &mut Ui,
        report: &Report,
        sense: Sense,
    ) -> Option<(Response, Option<io::Spot>)> {
        let answer = self.answer(report)?;
        let width = ui.available_width().floor();
        let key = (
            self.found.latest_key()?.clone(),
            report.clone(),
            width.to_bits(),
        );
        let painter = ui.painter().clone();
        let measure = |text: &str, size: f32| {
            let font = FontId::proportional(size);
            let text = painter.layout_no_wrap(text.into(), font, egui::Color32::WHITE);
            text.size().x
        };
        let scene = self.scene.get(key, || io::chart(&answer, width, &measure));
        let scene = scene.as_ref()?;
        Some(draw(ui, scene, &answer.report.name, sense))
    }

    /// Draws the table. `menu` is called for every figure and name that can be asked about, with
    /// its row and column; without it nothing in the table acts.
    pub fn table(
        &mut self,
        ui: &mut Ui,
        report: &Report,
        most: usize,
        height: f32,
        folded: &mut BTreeSet<Vec<Key>>,
        mut menu: Option<&mut Menu>,
    ) {
        let Some(answer) = self.answer(report) else {
            return;
        };
        let titles = answer.columns();
        let key = (
            self.found.latest_key().expect("answered").clone(),
            folded.clone(),
        );
        let lines = self.lines.get(key, || lines(&answer, &titles, folded));
        let mut columns = vec![wide(answer.levels.join(" / "), 180.0)];
        let widths = lines.widths.iter().copied().chain([lines.widths[0], 74.0]);
        // The last figure is a share, unless it is a total.
        let last = titles.len() - 1;
        columns.extend(titles.iter().zip(widths).enumerate().map(|(i, (t, w))| {
            let share = i == last && titles[i] != "Total";
            num(t.clone(), if share { 74.0 } else { w })
        }));
        let p = palette(ui);
        let pivot = &answer.pivot;
        let count = lines.rows.len().min(most);
        let mut turned = None;
        Table::new("report", columns)
            .max_height(height)
            .with_total()
            .show(ui, count, |line, i| {
                let at = lines.rows.get(i).copied().filter(|_| i < count);
                let row = at.map(|r| &pivot.rows[r]);
                let name = row.map_or("Total", |r| &r.member.name);
                let strong = row.is_none_or(|r| r.is_parent);
                let text = |t: &str| if strong { bold(t) } else { RichText::new(t) };
                let full = at.map_or("Total".into(), |r| path(&answer, r));
                line.cell(|ui| {
                    if let Some(row) = row {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.add_space(row.depth as f32 * 16.0);
                        if row.is_parent && menu.is_some() {
                            let key = member_path(row);
                            let open = !folded.contains(&key);
                            if toggle(ui, open, &full) {
                                turned = Some(key);
                            }
                        } else if answer.levels.len() > 1 {
                            ui.add_space(20.0);
                        }
                    }
                    match (&mut menu, at) {
                        (Some(menu), Some(_)) => {
                            let response = crate::widgets::act(ui, text(name), &full);
                            menu(&response, &answer, at, None);
                        }
                        _ => {
                            ui.add(egui::Label::new(text(name)).truncate());
                        }
                    }
                });
                let cells = row.map_or(&pivot.totals, |r| &r.cells);
                for (c, figure) in answer.figures(cells).into_iter().enumerate() {
                    let (words, zero) = figure_words(figure, answer.decimals);
                    let color = if zero {
                        p.weak
                    } else if is_stopped(&answer, at, c) && !matches!(figure, Figure::Growth(_)) {
                        p.stopped
                    } else if matches!(figure, Figure::Amount(_) | Figure::Change(_)) {
                        p.ink
                    } else {
                        p.weak
                    };
                    let shown = text(&words).color(color);
                    let column = (c < pivot.columns.len()).then_some(c);
                    // A sum has figures behind it; a change or a share of all has none.
                    let acts = column.is_some() || matches!(figure, Figure::Amount(_));
                    match &mut menu {
                        Some(menu) if acts && !zero => {
                            let response =
                                line.act(shown, &format!("{full}, {}: {words}", titles[c]));
                            menu(&response, &answer, at, column);
                        }
                        _ => {
                            line.text(shown);
                        }
                    }
                }
            });
        if let Some(key) = turned
            && !folded.remove(&key)
        {
            folded.insert(key);
        }
        if lines.rows.len() > count {
            weak(
                ui,
                format!("The first {count} of {} rows.", lines.rows.len()),
            );
        }
    }
}

fn lines(answer: &Answer, titles: &[String], folded: &BTreeSet<Vec<Key>>) -> Lines {
    let pivot = &answer.pivot;
    let mut rows = Vec::new();
    let mut hidden = usize::MAX;
    for (i, row) in pivot.rows.iter().enumerate() {
        if row.depth > hidden {
            continue;
        }
        hidden = usize::MAX;
        rows.push(i);
        if row.is_parent && folded.contains(&member_path(row)) {
            hidden = row.depth;
        }
    }
    let width = |title: usize, values: &mut dyn Iterator<Item = Decimal>| {
        let longest = values
            .map(|v| grouped(v, answer.decimals).chars().count())
            .max();
        // Two sides have to be told apart by their titles; other titles may be cut.
        let most = if pivot.compares { 230.0 } else { 116.0 };
        let title = (titles[title].chars().count() as f32 * 6.4 + 14.0).min(most);
        (longest.unwrap_or(0) as f32 * 7.4 + 14.0)
            .clamp(82.0, 170.0)
            .max(title)
    };
    let mut widths: Vec<f32> = (0..pivot.columns.len())
        .map(|c| {
            let cells = pivot.rows.iter().map(|r| r.cells[c]);
            width(c, &mut cells.chain([pivot.totals[c]]))
        })
        .collect();
    // The change, or the total: no longer than all columns together.
    widths.push(width(
        pivot.columns.len(),
        &mut std::iter::once(pivot.totals.iter().map(|t| t.abs()).sum::<Decimal>()),
    ));
    Lines { rows, widths }
}

fn member_path(row: &PivotRow) -> Vec<Key> {
    let mut path = row.above.clone();
    path.push(row.member.key.clone());
    path
}

/// The rows above a row and the row itself, outermost first.
pub fn above(answer: &Answer, row: usize) -> Vec<usize> {
    let rows = &answer.pivot.rows;
    let mut out = vec![row];
    for i in (0..row).rev() {
        if rows[i].depth < rows[out[out.len() - 1]].depth {
            out.push(i);
        }
    }
    out.reverse();
    out
}

/// Such as `Research, Nimbus Cloud`.
fn path(answer: &Answer, row: usize) -> String {
    let names: Vec<&str> = above(answer, row)
        .into_iter()
        .map(|r| answer.pivot.rows[r].member.name.as_str())
        .collect();
    names.join(", ")
}

/// A figure as written in a table, and whether it is nothing.
pub fn figure_words(figure: Figure, decimals: u8) -> (String, bool) {
    let percent = |share: Option<f64>, sign: bool| match share {
        None => ("–".to_string(), true),
        Some(share) => {
            let plus = if sign && share >= 0.0005 { "+" } else { "" };
            let text = format!("{plus}{:.1}%", share * 100.0).replace('-', "\u{2212}");
            (text, share == 0.0)
        }
    };
    match figure {
        Figure::Amount(a) | Figure::Change(a) if a.is_zero() => ("–".into(), true),
        Figure::Amount(a) => (grouped(a, decimals), false),
        Figure::Change(a) => (crate::widgets::signed(a, decimals), false),
        Figure::Share(share) => percent(share, false),
        Figure::Growth(share) => percent(share, true),
    }
}

/// Cost that did not reach the tier wears its colour, by row or by column.
fn is_stopped(answer: &Answer, row: Option<usize>, column: usize) -> bool {
    let pivot = &answer.pivot;
    let stopped = |key: &Key| *key == Key::Unallocated;
    answer.report.analysis.include == Include::Unallocated
        || row.is_some_and(|r| {
            let row = &pivot.rows[r];
            stopped(&row.member.key) || row.above.iter().any(stopped)
        })
        || pivot.columns.get(column).is_some_and(|c| stopped(&c.key))
}

fn toggle(ui: &mut Ui, open: bool, name: &str) -> bool {
    let (_, response) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    let verb = if open { "Collapse" } else { "Expand" };
    response
        .widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, format!("{verb} {name}")));
    egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &response);
    crate::widgets::focus_ring(ui, &response);
    response.clicked()
}

/// Paints a chart. The table has all its figures, so the keyboard does not stop here.
fn draw(ui: &mut Ui, scene: &io::Scene, name: &str, sense: Sense) -> (Response, Option<io::Spot>) {
    let (rect, response) = ui.allocate_exact_size(vec2(scene.width, scene.height), sense);
    let name = format!("Chart of {name}");
    response.widget_info(|| egui::WidgetInfo::labeled(Role::Image, true, &name));
    let place = |[x, y]: [f32; 2]| pos2(rect.left() + x, rect.top() + y);
    let area = |[x, y, w, h]: [f32; 4]| Rect::from_min_size(place([x, y]), vec2(w, h));
    // The first one under the pointer is the one meant.
    let spot = response
        .hover_pos()
        .and_then(|at| scene.spots.iter().find(|s| area(s.rect).contains(at)));
    let p = palette(ui);
    let painter = ui.painter();
    if let Some(spot) = spot {
        painter.rect_filled(area(spot.rect), 2.0, p.accent_soft.gamma_multiply(0.6));
    }
    for mark in &scene.marks {
        match mark {
            io::Mark::Bar {
                rect,
                paint: color,
                round,
            } => {
                let r = 4f32.min(rect[2]).min(rect[3] / 2.0) as u8;
                let (left, right) = match round {
                    -1 => (r, 0),
                    1 => (0, r),
                    _ => (0, 0),
                };
                let corners = CornerRadius {
                    nw: left,
                    sw: left,
                    ne: right,
                    se: right,
                };
                painter.rect_filled(area(*rect), corners, paint(ui, *color));
            }
            io::Mark::Line {
                points,
                paint: color,
                width,
            } => {
                let points = points.iter().map(|at| place(*at)).collect();
                painter.line(points, Stroke::new(*width, paint(ui, *color)));
            }
            io::Mark::Dot {
                at,
                radius,
                paint: color,
            } => {
                painter.circle_filled(place(*at), radius + 2.0, p.surface);
                painter.circle_filled(place(*at), *radius, paint(ui, *color));
            }
            io::Mark::Text {
                at,
                text,
                size,
                align,
                paint: color,
            } => {
                let align = match align {
                    io::Align::Left => Align2::LEFT_CENTER,
                    io::Align::Center => Align2::CENTER_CENTER,
                    io::Align::Right => Align2::RIGHT_CENTER,
                };
                let font = FontId::proportional(*size);
                painter.text(place(*at), align, text, font, paint(ui, *color));
            }
        }
    }
    let spot = spot.cloned();
    let response = match &spot {
        Some(spot) => response.on_hover_text_at_pointer(&spot.text),
        None => response,
    };
    (response, spot)
}

/// Text for what a reader has to know before trusting the figures.
pub fn notes(ui: &mut Ui, answer: &Answer) {
    for note in &answer.notes {
        weak(ui, format!("Note: {note}"));
    }
}
