//! The picture of a report, as plain shapes. The app paints them and the HTML report writes them
//! as SVG, so both show the same chart.
//!
//! Colours are roles. Series take theirs in a fixed order that was checked for colour blindness
//! on both surfaces; orange stays with unallocated cost, as everywhere in CostCraft.

use costcraft_core::{Answer, Chart, Include, Key, PivotRow, Show};

/// Series told apart by colour. The rest are added together.
const MAX_SERIES: usize = 6;
const MAX_BARS: usize = 20;
const TEXT: f32 = 12.0;
const TICK: f32 = 11.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// 0 to 5.
    Series(usize),
    Others,
    /// Cost that did not reach the tier.
    Stopped,
    /// What the current figures are compared with.
    Before,
    Ink,
    Weak,
    Grid,
    Axis,
}

impl Paint {
    /// As `(light, dark)`, in RGB.
    pub fn rgb(self) -> (u32, u32) {
        match self {
            Paint::Series(0) => (0x257DE0, 0x338CED),
            Paint::Series(1) => (0x00B894, 0x00A888),
            Paint::Series(2) => (0xF2A600, 0xD28E05),
            Paint::Series(3) => (0x6A4CE2, 0x9887EF),
            Paint::Series(4) => (0x008A17, 0x0AAC23),
            Paint::Series(_) => (0xEE7FAC, 0xE24D8B),
            Paint::Others => (0x8A979E, 0x7D8B93),
            Paint::Stopped => (0xA84400, 0xF29B4B),
            Paint::Before => (0xA9BAC3, 0x566973),
            Paint::Ink => (0x142027, 0xE8EEF0),
            Paint::Weak => (0x52626B, 0x9FB0B8),
            Paint::Grid => (0xE4EAED, 0x2A343A),
            Paint::Axis => (0xB4C0C7, 0x4A5860),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Positions are in points from the top left corner.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// `round` tells which end is away from the baseline: -1 left, 1 right, 0 neither.
    Bar {
        rect: [f32; 4],
        paint: Paint,
        round: i8,
    },
    Line {
        points: Vec<[f32; 2]>,
        paint: Paint,
        width: f32,
    },
    /// With a ring in the colour of the surface around it.
    Dot {
        at: [f32; 2],
        radius: f32,
        paint: Paint,
    },
    /// `at` is on the vertical middle of the text.
    Text {
        at: [f32; 2],
        text: String,
        size: f32,
        align: Align,
        paint: Paint,
    },
}

/// Where the pointer finds a figure.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    /// Left, top, width, height.
    pub rect: [f32; 4],
    pub text: String,
    /// Position in [`costcraft_core::Pivot::rows`] and in its columns, when it is one of them.
    pub row: Option<usize>,
    pub column: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub marks: Vec<Mark>,
    pub spots: Vec<Spot>,
}

/// Such as `1.2M`, for a chart. The table has the whole figure.
pub fn compact(value: f64) -> String {
    let size = value.abs();
    let (scaled, unit) = match size {
        s if s >= 999_500_000.0 => (value / 1e9, "B"),
        s if s >= 999_500.0 => (value / 1e6, "M"),
        s if s >= 9_999.5 => (value / 1e3, "K"),
        _ => (value, ""),
    };
    let decimals = usize::from(!unit.is_empty() && scaled.abs() < 99.95);
    let mut text = format!("{scaled:.decimals$}");
    if decimals > 0
        && let Some(whole) = text.strip_suffix(".0")
    {
        text = whole.into();
    }
    if unit.is_empty() && size >= 999.5 {
        let digits = text.len() - 3;
        text.insert(digits, ',');
    }
    if text.trim_matches(['-', '0', '.']).is_empty() {
        text = "0".into();
    }
    text.replace('-', "−") + unit
}

struct Item {
    name: String,
    paint: Paint,
    /// The pivot's rows or columns in it.
    of: Vec<usize>,
}

impl Item {
    fn one(&self) -> Option<usize> {
        match self.of.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }
}

/// Gives each member its colour, and adds together those beyond the last colour.
fn items(members: impl Iterator<Item = (usize, Key, String)>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut others: Vec<Item> = Vec::new();
    let mut last: Vec<Item> = Vec::new();
    for (at, key, name) in members {
        let mut item = Item {
            name,
            paint: Paint::Others,
            of: vec![at],
        };
        match key {
            Key::Value(_) | Key::None if out.len() < MAX_SERIES => {
                item.paint = Paint::Series(out.len());
                out.push(item);
            }
            Key::Value(_) | Key::None | Key::Others => others.push(item),
            Key::Unallocated => {
                item.paint = Paint::Stopped;
                last.push(item);
            }
            Key::WithoutTier => {
                item.paint = Paint::Before;
                last.push(item);
            }
        }
    }
    if others.len() > 1 {
        out.push(Item {
            name: "All others".into(),
            paint: Paint::Others,
            of: others.into_iter().flat_map(|i| i.of).collect(),
        });
    } else {
        out.extend(others);
    }
    out.extend(last);
    out
}

struct Canvas<'a> {
    scene: Scene,
    measure: &'a dyn Fn(&str, f32) -> f32,
}

impl Canvas<'_> {
    fn text(&mut self, at: [f32; 2], text: String, size: f32, align: Align, paint: Paint) {
        self.scene.marks.push(Mark::Text {
            at,
            text,
            size,
            align,
            paint,
        });
    }

    fn line(&mut self, points: Vec<[f32; 2]>, paint: Paint, width: f32) {
        self.scene.marks.push(Mark::Line {
            points,
            paint,
            width,
        });
    }

    fn bar(&mut self, rect: [f32; 4], paint: Paint, round: i8) {
        if rect[2] > 0.0 {
            self.scene.marks.push(Mark::Bar { rect, paint, round });
        }
    }

    fn fit(&self, text: &str, size: f32, width: f32) -> String {
        if (self.measure)(text, size) <= width {
            return text.into();
        }
        let mut out: String = text.into();
        while out.pop().is_some() {
            let cut = format!("{}…", out.trim_end());
            if (self.measure)(&cut, size) <= width {
                return cut;
            }
        }
        out
    }

    /// Returns the height it took.
    fn legend(&mut self, items: &[(String, Paint)]) -> f32 {
        let (mut x, mut y) = (0.0, 10.0);
        for (name, paint) in items {
            let name = self.fit(name, TEXT, 220.0);
            let width = 16.0 + (self.measure)(&name, TEXT) + 18.0;
            if x > 0.0 && x + width > self.scene.width {
                x = 0.0;
                y += 20.0;
            }
            self.bar([x, y - 5.0, 10.0, 10.0], *paint, 0);
            self.text([x + 16.0, y], name, TEXT, Align::Left, Paint::Ink);
            x += width;
        }
        y + 16.0
    }
}

/// Round steps that cover a range in about four of them.
fn step(range: f64) -> f64 {
    let raw = range / 4.0;
    let unit = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * unit)
        .find(|s| *s >= raw * 0.999)
        .unwrap_or(raw)
}

/// What a report is drawn as: bars, stacked bars or lines. `None` when it asks for no chart, or
/// there is nothing to draw.
pub(crate) fn form(answer: &Answer) -> Option<Chart> {
    let pivot = &answer.pivot;
    let question = &answer.report.analysis;
    let mut top = pivot.rows.iter().filter(|r| r.depth == 0);
    if answer.report.chart == Chart::None || !pivot.rows.iter().any(drawn) {
        return None;
    }
    let columns = pivot.columns.len();
    let over_time = question.columns.as_ref().is_some_and(|a| a.is_time()) && columns > 1
        || question.rows[0].is_time() && top.nth(1).is_some();
    Some(match answer.report.chart {
        _ if pivot.compares => Chart::Bars,
        Chart::Lines | Chart::Auto if over_time => Chart::Lines,
        Chart::Stacked | Chart::Auto if columns > 1 => Chart::Stacked,
        _ => Chart::Bars,
    })
}

fn drawn(row: &PivotRow) -> bool {
    row.cells.iter().any(|c| !c.is_zero())
}

/// Draws a report. `measure` gives the width of a text at a size. `None` when it asks for no
/// chart, or there is nothing to draw.
pub fn chart(answer: &Answer, width: f32, measure: &dyn Fn(&str, f32) -> f32) -> Option<Scene> {
    let form = form(answer)?;
    let pivot = &answer.pivot;
    let question = &answer.report.analysis;
    let rows: Vec<usize> = (0..pivot.rows.len())
        .filter(|r| pivot.rows[*r].depth == 0)
        .collect();
    let drawn = |r: &usize| drawn(&pivot.rows[*r]);
    let columns = pivot.columns.len();
    let time_columns = question.columns.as_ref().is_some_and(|a| a.is_time()) && columns > 1;

    // Shares are of the same figures as in the table.
    let shares = !pivot.compares && columns > 1 && answer.report.show != Show::Amounts;
    let value = |rows: &[usize], columns: &[usize]| -> f64 {
        let sum = |r: usize| -> f64 {
            columns
                .iter()
                .map(|c| pivot.rows[r].cells[*c].to_f64())
                .sum()
        };
        let part: f64 = rows.iter().map(|r| sum(*r)).sum();
        let whole = match (shares, answer.report.show) {
            (true, Show::ShareOfRow) => rows.iter().map(|r| pivot.rows[*r].total().to_f64()).sum(),
            (true, _) => columns.iter().map(|c| pivot.totals[*c].to_f64()).sum(),
            _ => 1.0,
        };
        if whole == 0.0 { 0.0 } else { part / whole }
    };
    let label = |v: f64| {
        if shares {
            format!("{:.1}%", v * 100.0).replace('-', "−")
        } else {
            compact(v)
        }
    };
    let mut c = Canvas {
        scene: Scene {
            width,
            ..Scene::default()
        },
        measure,
    };
    let member = |r: usize| {
        (
            r,
            pivot.rows[r].member.key.clone(),
            pivot.rows[r].member.name.clone(),
        )
    };
    let column = |i: usize| {
        (
            i,
            pivot.columns[i].key.clone(),
            pivot.columns[i].name.clone(),
        )
    };

    if form == Chart::Lines {
        let (series, times): (Vec<Item>, Vec<(usize, String)>) = if time_columns {
            (
                items(rows.iter().copied().filter(drawn).map(member)),
                (0..columns).map(|i| (i, column(i).2)).collect(),
            )
        } else {
            let mut series = items((0..columns).map(column));
            if let [only] = series.as_mut_slice() {
                only.paint = Paint::Series(0);
            }
            (series, rows.iter().map(|r| (*r, member(*r).2)).collect())
        };
        let at = |s: &Item, t: usize| {
            if time_columns {
                value(&s.of, &[t])
            } else {
                value(&[t], &s.of)
            }
        };
        let stopped = question.include == Include::Unallocated && series.len() == 1;
        lines(&mut c, &series, &times, &at, &label, stopped, time_columns);
    } else {
        let some: Vec<usize> = rows.iter().copied().filter(drawn).collect();
        // Months stay in order; anything else is already largest first, the rest at the end.
        let shown = &some[..some.len().min(MAX_BARS)];
        let parts = match form {
            Chart::Stacked => items((0..columns).map(column)),
            _ => vec![],
        };
        bars(&mut c, answer, shown, &parts, &value, &label);
        if some.len() > shown.len() {
            let text = format!(
                "The first {} of {} rows. The table has them all.",
                shown.len(),
                some.len()
            );
            let y = c.scene.height + 8.0;
            c.text([0.0, y], text, TICK, Align::Left, Paint::Weak);
            c.scene.height += 20.0;
        }
    }
    Some(c.scene)
}

type Value<'a> = &'a dyn Fn(&[usize], &[usize]) -> f64;
type Label<'a> = &'a dyn Fn(f64) -> String;

/// Horizontal bars: one for each row, two when it compares, or one divided into `parts`.
fn bars(
    c: &mut Canvas,
    answer: &Answer,
    rows: &[usize],
    parts: &[Item],
    value: Value,
    label: Label,
) {
    let pivot = &answer.pivot;
    let all: Vec<usize> = (0..pivot.columns.len()).collect();
    let compares = pivot.compares;
    let mut top = 0.0;
    if compares {
        let legend: Vec<(String, Paint)> = pivot
            .columns
            .iter()
            .zip([Paint::Before, Paint::Series(0)])
            .map(|(m, paint)| (m.name.clone(), paint))
            .collect();
        top = c.legend(&legend);
        let note = "The figure beside the bars is the change.".to_string();
        c.text([0.0, top + 2.0], note, TICK, Align::Left, Paint::Weak);
        top += 14.0;
    } else if !parts.is_empty() {
        let legend: Vec<(String, Paint)> =
            parts.iter().map(|p| (p.name.clone(), p.paint)).collect();
        top = c.legend(&legend);
    }

    // The ends of what each row draws, on both sides of zero.
    let ends = |r: usize| -> (f64, f64) {
        let list: Vec<f64> = if compares {
            return all.iter().fold((0f64, 0f64), |(lo, hi), i| {
                let v = value(&[r], &[*i]);
                (lo.min(v), hi.max(v))
            });
        } else if parts.is_empty() {
            vec![value(&[r], &all)]
        } else {
            parts.iter().map(|p| value(&[r], &p.of)).collect()
        };
        let sum = |keep: fn(&f64) -> bool| list.iter().copied().filter(keep).sum::<f64>();
        (sum(|v| *v < 0.0), sum(|v| *v > 0.0))
    };
    let (lo, hi) = rows.iter().fold((0f64, 0f64), |(lo, hi), r| {
        let (a, b) = ends(*r);
        (lo.min(a), hi.max(b))
    });
    let names: Vec<&str> = rows
        .iter()
        .map(|r| pivot.rows[*r].member.name.as_str())
        .collect();
    let widest = names
        .iter()
        .map(|n| (c.measure)(n, TEXT))
        .fold(0.0, f32::max);
    let left = widest.min(c.scene.width * 0.34).min(260.0) + 12.0;
    let room = 74.0;
    let before = if lo < 0.0 { room } else { 0.0 };
    let from = left + before;
    let plot = (c.scene.width - room - from).max(40.0);
    let x = |v: f64| from + ((v - lo) / (hi - lo).max(f64::MIN_POSITIVE)) as f32 * plot;
    let pitch = if compares { 30.0 } else { 26.0 };

    for (i, r) in rows.iter().enumerate() {
        let row = &pivot.rows[*r];
        let y = top + pitch * i as f32;
        let middle = y + pitch / 2.0;
        let name = c.fit(&row.member.name, TEXT, left - 12.0);
        c.text([left - 12.0, middle], name, TEXT, Align::Right, Paint::Ink);
        let one = match row.member.key {
            Key::Unallocated => Paint::Stopped,
            Key::Others => Paint::Others,
            _ if answer.report.analysis.include == Include::Unallocated => Paint::Stopped,
            _ => Paint::Series(0),
        };
        let mut draw = |v: f64, y: f32, thick: f32, paint: Paint| {
            let (a, b) = (x(v.min(0.0)), x(v.max(0.0)));
            c.bar([a, y, b - a, thick], paint, if v < 0.0 { -1 } else { 1 });
        };
        let (low, high) = ends(*r);
        let (figure, tip) = if compares {
            let (a, b) = (value(&[*r], &[0]), value(&[*r], &[1]));
            draw(a, middle - 10.0, 9.0, Paint::Before);
            draw(b, middle + 1.0, 9.0, one);
            let change = b - a;
            let sign = if change > 0.0 { "+" } else { "" };
            (format!("{sign}{}", label(change)), change)
        } else if parts.is_empty() {
            let v = value(&[*r], &all);
            draw(v, middle - 7.0, 14.0, one);
            (label(v), v)
        } else {
            let (mut down, mut up) = (0f64, 0f64);
            let last = |positive: bool| {
                let drawn = |p: &&Item| {
                    let v = value(&[*r], &p.of);
                    v != 0.0 && (v > 0.0) == positive
                };
                parts.iter().rev().find(drawn).map(|p| p.of[0])
            };
            for part in parts {
                let v = value(&[*r], &part.of);
                if v == 0.0 {
                    continue;
                }
                let end = if v < 0.0 { &mut down } else { &mut up };
                let (a, b) = (x(end.min(*end + v)), x(end.max(*end + v)));
                *end += v;
                let ends_here = last(v > 0.0) == Some(part.of[0]);
                let round = match (ends_here, v > 0.0) {
                    (false, _) => 0,
                    (true, true) => 1,
                    (true, false) => -1,
                };
                // Two points of surface tell neighbours apart.
                let gap = if ends_here || b - a < 4.0 { 0.0 } else { 2.0 };
                let a = if v < 0.0 { a + gap } else { a };
                c.bar([a, middle - 7.0, b - a - gap, 14.0], part.paint, round);
                c.scene.spots.push(Spot {
                    rect: [a, y, (b - a).max(4.0), pitch],
                    text: format!("{}\n{}: {}", row.member.name, part.name, label(v)),
                    row: Some(*r),
                    column: part.one(),
                });
            }
            let total = value(&[*r], &all);
            (label(total), total)
        };
        let below = if compares {
            low < 0.0 && high <= 0.0
        } else {
            tip < 0.0
        };
        let (at, align) = if below {
            (x(low) - 6.0, Align::Right)
        } else {
            (x(high) + 6.0, Align::Left)
        };
        c.text([at, middle], figure.clone(), TEXT, align, Paint::Ink);
        let mut text = row.member.name.clone();
        if compares {
            for (column, i) in pivot.columns.iter().zip(&all) {
                text += &format!("\n{}: {}", column.name, label(value(&[*r], &[*i])));
            }
            text += &format!("\nChange: {figure}");
        } else {
            text += &format!("\n{figure}");
        }
        // Below the spots of the parts, which come first.
        c.scene.spots.push(Spot {
            rect: [0.0, y, c.scene.width, pitch],
            text,
            row: Some(*r),
            column: None,
        });
    }
    let bottom = top + pitch * rows.len() as f32;
    c.line(vec![[x(0.0), top], [x(0.0), bottom]], Paint::Axis, 1.0);
    c.scene.height = bottom + 4.0;
}

fn lines(
    c: &mut Canvas,
    series: &[Item],
    times: &[(usize, String)],
    at: &dyn Fn(&Item, usize) -> f64,
    label: Label,
    stopped: bool,
    series_are_rows: bool,
) {
    let paint = |s: &Item| if stopped { Paint::Stopped } else { s.paint };
    let mut top = 8.0;
    if series.len() > 1 {
        let legend: Vec<(String, Paint)> =
            series.iter().map(|s| (s.name.clone(), s.paint)).collect();
        top = c.legend(&legend) + 8.0;
    }
    let points: Vec<Vec<f64>> = series
        .iter()
        .map(|s| times.iter().map(|(t, _)| at(s, *t)).collect())
        .collect();
    let (lo, hi) = points
        .iter()
        .flatten()
        .fold((0f64, 0f64), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let step = step((hi - lo).max(1e-9));
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    // Only zeros still need an axis to lie on.
    let hi = if hi > lo { hi } else { lo + step };
    let ticks: Vec<f64> = (0..=((hi - lo) / step).round() as usize)
        .map(|i| lo + step * i as f64)
        .collect();
    let left = ticks
        .iter()
        .map(|t| (c.measure)(&label(*t), TICK))
        .fold(0.0, f32::max)
        + 10.0;
    let ends: Vec<f64> = points.iter().filter_map(|p| p.last().copied()).collect();
    let plot = 200.0;
    let y = |v: f64| top + ((hi - v) / (hi - lo)) as f32 * plot;
    // Named at the end only where the ends stand apart; the legend always names them.
    let mut order: Vec<f32> = ends.iter().map(|v| y(*v)).collect();
    order.sort_by(f32::total_cmp);
    let apart = series.len() <= 4 && order.windows(2).all(|w| w[1] - w[0] >= 14.0);
    let right = if apart { 64.0 } else { 14.0 };
    let width = (c.scene.width - left - right).max(40.0);
    // Half a month of air on both sides, so that the first point is off the axis.
    let slot = width / times.len() as f32;
    let x = |i: usize| left + slot * (i as f32 + 0.5);

    for t in &ticks {
        let zero = t.abs() < step / 2.0;
        let paint = if zero { Paint::Axis } else { Paint::Grid };
        c.line(vec![[left, y(*t)], [left + width, y(*t)]], paint, 1.0);
        c.text(
            [left - 8.0, y(*t)],
            label(*t),
            TICK,
            Align::Right,
            Paint::Weak,
        );
    }
    let widest = times
        .iter()
        .map(|(_, n)| (c.measure)(n, TICK))
        .fold(0.0, f32::max);
    let every = (((widest + 10.0) / slot).ceil() as usize).max(1);
    let bottom = top + plot;
    for (i, (_, name)) in times.iter().enumerate().step_by(every) {
        c.text(
            [x(i), bottom + 14.0],
            name.clone(),
            TICK,
            Align::Center,
            Paint::Weak,
        );
    }
    // The first series is the largest, so it goes on top.
    for (s, values) in series.iter().zip(&points).rev() {
        let line: Vec<[f32; 2]> = values
            .iter()
            .enumerate()
            .map(|(i, v)| [x(i), y(*v)])
            .collect();
        let last = line[line.len() - 1];
        c.line(line, paint(s), 2.0);
        c.scene.marks.push(Mark::Dot {
            at: last,
            radius: 4.0,
            paint: paint(s),
        });
        if apart {
            let text = label(values[values.len() - 1]);
            c.text(
                [last[0] + 9.0, last[1]],
                text,
                TEXT,
                Align::Left,
                Paint::Ink,
            );
        }
    }
    for (i, (t, name)) in times.iter().enumerate() {
        let mut text = name.clone();
        for (s, values) in series.iter().zip(&points) {
            text += &format!("\n{}: {}", s.name, label(values[i]));
        }
        c.scene.spots.push(Spot {
            rect: [x(i) - slot / 2.0, top, slot, plot],
            text,
            row: (!series_are_rows).then_some(*t),
            column: series_are_rows.then_some(*t),
        });
    }
    c.scene.height = bottom + 26.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_short_and_keep_their_sign() {
        for (value, text) in [
            (0.0, "0"),
            (-0.2, "0"),
            (12.0, "12"),
            (1234.4, "1,234"),
            (9999.9, "10K"),
            (-107_067.0, "−107K"),
            (2_655_031.0, "2.7M"),
            (999_600.0, "1M"),
            (3.2e9, "3.2B"),
        ] {
            assert_eq!(compact(value), text);
        }
        for (range, wanted) in [(100.0, 25.0), (7.0, 2.0), (3_900_000.0, 1_000_000.0)] {
            assert_eq!(step(range), wanted);
        }
    }
}
