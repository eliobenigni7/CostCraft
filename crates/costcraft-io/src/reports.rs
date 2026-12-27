//! Reports as a page anyone can open and print, a workbook with charts, or a flat file.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use costcraft_core::*;
use rust_xlsxwriter::{self as xlsx, ChartType, Color, Format, Url, XlsxError};

use crate::chart::{Align, Mark, Paint, Scene, chart, form};
use crate::disk::{commit, file_error, stage};
use crate::export::{
    Cell, Line, MAX_TEXT, Table, line, text, total, unwritten, workbook, write_csv,
};
use crate::{Error, now};

fn cells(figures: Vec<Figure>) -> impl Iterator<Item = Cell> {
    figures.into_iter().map(|f| match f {
        Figure::Amount(amount) => Cell::Amount(amount),
        Figure::Share(share) | Figure::Growth(share) => Cell::Share(share),
        Figure::Change(amount) => Cell::Amount(amount),
    })
}

/// The answer as a tree, with a total.
fn tree(answer: &Answer) -> Table {
    let mut columns = vec![answer.levels.join(" / ")];
    columns.extend(answer.columns());
    let mut lines: Vec<Line> = answer
        .pivot
        .rows
        .iter()
        .map(|row| Line {
            cells: std::iter::once(text(&row.member.name))
                .chain(cells(answer.figures(&row.cells)))
                .collect(),
            bold: row.is_parent,
            depth: row.depth,
        })
        .collect();
    lines.push(total(
        std::iter::once(text("Total"))
            .chain(cells(answer.figures(&answer.pivot.totals)))
            .collect(),
    ));
    let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
    Table::new(&answer.report.name, &columns, lines)
}

fn settings<'a>(runs: &[&'a Run]) -> Result<&'a Settings, Error> {
    match runs.last() {
        Some(run) => Ok(&run.model.settings),
        None => Err(costcraft_core::Error::invalid("there is nothing to deliver").into()),
    }
}

/// One row for each innermost member with a column for each level, for other tools to read.
/// There are no totals in it, so that nothing counts twice.
pub fn export_report_csv(answer: &Answer, path: &Path) -> Result<(), Error> {
    let mut columns = answer.levels.clone();
    columns.extend(answer.columns());
    let mut names: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for row in &answer.pivot.rows {
        names.truncate(row.depth);
        names.push(&row.member.name);
        if row.is_parent {
            continue;
        }
        let levels = (0..answer.levels.len()).map(|at| text(names.get(at).copied().unwrap_or("")));
        lines.push(line(
            levels.chain(cells(answer.figures(&row.cells))).collect(),
        ));
    }
    let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
    let table = Table::new(&answer.report.name, &columns, lines);
    let (temp, ()) = stage(path, |out| {
        write_csv(&table, answer.decimals, out).map_err(file_error(path))
    })?;
    commit(temp, path)
}

/// A workbook with a page of contents, then a sheet with a table and a chart for each report.
pub fn export_reports_xlsx(runs: &[&Run], answers: &[Answer], path: &Path) -> Result<(), Error> {
    let settings = settings(runs)?;
    let contents = Table::new("Contents", &["Report", "About", "Note"], vec![]);
    let tables: Vec<Table> = std::iter::once(contents)
        .chain(answers.iter().map(tree))
        .collect();
    let mut book = workbook(&tables, settings.decimals)
        .and_then(|mut book| {
            finish(&mut book, answers, settings)?;
            Ok(book)
        })
        .map_err(|e| unwritten(path, e))?;
    let (temp, ()) = stage(path, |out| {
        book.save_to_writer(out).map_err(|e| unwritten(path, e))
    })?;
    commit(temp, path)
}

fn finish(
    book: &mut xlsx::Workbook,
    answers: &[Answer],
    settings: &Settings,
) -> Result<(), XlsxError> {
    let names: Vec<String> = book.worksheets().iter().map(|s| s.name()).collect();
    let contents = &mut book.worksheets_mut()[0];
    let wrap = Format::new().set_text_wrap();
    let short = |text: &str| -> String { text.chars().take(MAX_TEXT).collect() };
    for ((row, answer), sheet) in (1u32..).zip(answers).zip(&names[1..]) {
        let quoted = sheet.replace('\'', "''");
        let link = Url::new(format!("internal:'{quoted}'!A1")).set_text(short(&answer.report.name));
        contents.write_url(row, 0, link)?;
        contents.write_string(row, 1, short(&answer.about))?;
        let note: Vec<&str> = std::iter::once(answer.report.note.as_str())
            .chain(answer.filters.iter().map(String::as_str))
            .chain(answer.notes.iter().map(String::as_str))
            .filter(|n| !n.is_empty())
            .collect();
        contents.write_string_with_format(row, 2, short(&note.join("\n")), &wrap)?;
    }
    let last = answers.len() as u32 + 2;
    let about = format!("{}, amounts in {}", settings.name, settings.currency);
    contents.write_string(last, 0, short(&about))?;
    for (column, width) in [(0, 46.0), (1, 34.0), (2, 70.0)] {
        contents.set_column_width(column, width)?;
    }
    for ((sheet, name), answer) in book.worksheets_mut()[1..]
        .iter_mut()
        .zip(&names[1..])
        .zip(answers)
    {
        if let Some(chart) = native_chart(answer, name) {
            // Below a wide table, where a printed page would shrink both to fit them side by side.
            let (columns, rows) = (
                answer.columns().len() as u16,
                answer.pivot.rows.len() as u32,
            );
            let (row, column) = if columns > 6 {
                (rows + 3, 0)
            } else {
                (1, columns + 2)
            };
            sheet.insert_chart(row, column, &chart)?;
        }
    }
    Ok(())
}

/// ponytail: rows of a nested table are not next to each other, which a series needs, so nested
/// reports have only their table; a hidden sheet with the chart's rows would do it.
fn native_chart(answer: &Answer, sheet: &str) -> Option<xlsx::Chart> {
    let pivot = &answer.pivot;
    let form = form(answer)?;
    if answer.levels.len() > 1 {
        return None;
    }
    let lines = form == Chart::Lines;
    let time_rows = answer.report.analysis.rows[0].is_time();
    // Every month is a point; other members beyond 20 are too many to draw.
    let most = |all: usize, time: bool| if time { all } else { all.min(20) };
    let rows = most(pivot.rows.len(), time_rows) as u32;
    let time_columns = answer.report.analysis.columns.as_ref();
    let time_columns = time_columns.is_some_and(Axis::is_time);
    let columns = most(pivot.columns.len(), time_columns) as u16;
    let mut chart = xlsx::Chart::new(match form {
        Chart::Lines => ChartType::Line,
        Chart::Stacked => ChartType::BarStacked,
        _ => ChartType::Bar,
    });
    let color = |key: &Key, at: usize| -> Color {
        let paint = match key {
            Key::Unallocated => Paint::Stopped,
            Key::Others => Paint::Others,
            Key::WithoutTier => Paint::Before,
            _ if at < 6 => Paint::Series(at),
            _ => Paint::Others,
        };
        Color::RGB(paint.rgb().0)
    };
    // Months across are the points of a line, and rows are its series; otherwise the reverse.
    let series_are_rows = lines && !time_rows;
    if series_are_rows {
        for (at, row) in (1u32..=rows).zip(&pivot.rows) {
            chart
                .add_series()
                .set_name((sheet, at, 0))
                .set_categories((sheet, 0, 1, 0, columns))
                .set_values((sheet, at, 1, at, columns))
                .set_format(
                    xlsx::ChartFormat::new().set_line(
                        xlsx::ChartLine::new()
                            .set_color(color(&row.member.key, at as usize - 1))
                            .set_width(2.0),
                    ),
                );
        }
    } else {
        for (at, column) in (1u16..=columns).zip(&pivot.columns) {
            let paint = match (pivot.compares, at) {
                (true, 1) => Color::RGB(Paint::Before.rgb().0),
                (true, _) => Color::RGB(Paint::Series(0).rgb().0),
                _ => color(&column.key, usize::from(at) - 1),
            };
            let format = if lines {
                xlsx::ChartFormat::new()
                    .set_line(xlsx::ChartLine::new().set_color(paint).set_width(2.0))
                    .clone()
            } else {
                xlsx::ChartFormat::new()
                    .set_solid_fill(xlsx::ChartSolidFill::new().set_color(paint))
                    .clone()
            };
            chart
                .add_series()
                .set_name((sheet, 0, at))
                .set_categories((sheet, 1, 0, rows, 0))
                .set_values((sheet, 1, at, rows, at))
                .set_format(&mut format.clone());
        }
    }
    if chart_series(series_are_rows, rows, columns) == 1 {
        chart.legend().set_hidden();
    } else {
        chart
            .legend()
            .set_position(xlsx::ChartLegendPosition::Bottom);
    }
    // The library calls the axis of the bars' names y, as it is drawn.
    let values = if lines {
        chart.y_axis()
    } else {
        chart.x_axis()
    };
    let grid = Color::RGB(Paint::Grid.rgb().0);
    let shares = answer.report.show != Show::Amounts && !pivot.compares && pivot.columns.len() > 1;
    let mut cells = pivot.rows.iter().flat_map(|r| &r.cells);
    if shares && answer.report.show == Show::ShareOfRow && !cells.any(|c| c.is_negative()) {
        values.set_max(1.0);
    }
    values
        .set_num_format(if shares { "0%" } else { "#,##0" })
        .set_major_gridlines_line(xlsx::ChartLine::new().set_color(grid));
    if !lines {
        // Excel draws the first bar at the bottom.
        chart.y_axis().set_reverse();
    }
    let mut title: String = answer.report.name.chars().take(120).collect();
    if (rows as usize) < pivot.rows.len() {
        title += &format!(", the first {rows} of {} rows", pivot.rows.len());
    }
    // The library reads such a title as a formula. The sheet carries the name too.
    if title.starts_with('=') || title.contains('!') {
        chart.title().set_hidden();
    } else {
        chart.title().set_name(&title);
    }
    chart.set_width(760).set_height(if lines {
        380
    } else {
        (140 + rows * if pivot.compares { 36 } else { 24 }).max(260)
    });
    Some(chart)
}

fn chart_series(series_are_rows: bool, rows: u32, columns: u16) -> u32 {
    if series_are_rows {
        rows
    } else {
        columns.into()
    }
}

/// One page that needs nothing else: no scripts, no fonts and no network, so it can be mailed,
/// kept and printed to PDF.
pub fn export_reports_html(runs: &[&Run], answers: &[Answer], path: &Path) -> Result<(), Error> {
    let settings = settings(runs)?;
    let page = html(runs, answers, settings);
    let (temp, ()) = stage(path, |out| {
        out.write_all(page.as_bytes()).map_err(file_error(path))
    })?;
    commit(temp, path)
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// With thousands separators and a real minus sign.
fn grouped(amount: Decimal, decimals: u8) -> String {
    let text = amount.to_fixed(decimals);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => ("−", rest),
        None => ("", text.as_str()),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out += fraction;
    }
    out
}

fn percent(share: Option<f64>) -> String {
    share.map_or("–".into(), |s| {
        format!("{:.1}%", s * 100.0).replace('-', "−")
    })
}

const STYLE: &str = include_str!("report.css");

fn html(runs: &[&Run], answers: &[Answer], settings: &Settings) -> String {
    let decimals = settings.decimals;
    let rows = reconciliation(runs);
    let ledger = ledger_total(runs);
    let last = rows.last();
    let reached = last.map_or(Decimal::ZERO, |r| r.arrived);
    let stopped = last.map_or(Decimal::ZERO, |r| r.unallocated_before);
    let without = last.map_or(Decimal::ZERO, |r| r.without_tier);
    // Side by side, so they add up as shown.
    let (total, shown) = deliver(&[reached, stopped, without], decimals);
    let part = |amount: Decimal| {
        let share = (!ledger.is_zero()).then(|| amount.to_f64() / ledger.to_f64());
        format!("{} of the ledger", percent(share))
    };
    let lines: usize = runs
        .iter()
        .flat_map(|r| &r.batches)
        .map(|b| b.cells.len())
        .sum();
    let mut out = String::new();
    let mut colors = String::new();
    for (light, scheme) in [
        (true, ":root"),
        (false, "@media(prefers-color-scheme:dark){:root"),
    ] {
        let _ = write!(colors, "{scheme}{{");
        for (name, paint) in PAINTS {
            let (a, b) = paint.rgb();
            let _ = write!(colors, "--{name}:#{:06x};", if light { a } else { b });
        }
        colors += if light { "}" } else { "}}" };
    }
    let name = escape(&settings.name);
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta http-equiv=\"Content-Security-Policy\" \
         content=\"default-src 'none'; style-src 'unsafe-inline'\">\
         <title>{name}</title><style>{colors}{STYLE}</style></head><body><main>\n"
    );
    let about = answers.first().map_or("", |a| a.about.as_str());
    let _ = write!(
        out,
        "<header><h1>{name}</h1><p>{}Amounts in {}.</p></header>\n<dl class=\"facts\">",
        match about {
            "" => String::new(),
            about => format!("{}. ", escape(about)),
        },
        escape(&settings.currency)
    );
    let mut fact = |title: &str, class: &str, value: String, note: String| {
        let _ = write!(
            out,
            "<div><dt>{}</dt><dd class=\"{class}\">{value}</dd><dd class=\"weak\">{note}</dd></div>",
            escape(title)
        );
    };
    fact(
        "Ledger total",
        "",
        grouped(total, decimals),
        format!(
            "{} ledger lines",
            grouped(Decimal::from_units(lines as i64), 0)
        ),
    );
    let tier = last.map_or("", |r| r.name.as_str());
    fact(
        &format!("Reached {tier}"),
        "",
        grouped(shown[0], decimals),
        part(reached),
    );
    fact(
        "Unallocated",
        "stopped",
        grouped(shown[1], decimals),
        part(stopped),
    );
    if !without.is_zero() {
        fact(
            &format!("Periods without {tier}"),
            "",
            grouped(shown[2], decimals),
            part(without),
        );
    }
    out += "</dl>\n";
    if answers.len() > 1 {
        out += "<nav aria-label=\"Reports\"><ol>";
        for (i, answer) in answers.iter().enumerate() {
            let _ = write!(
                out,
                "<li><a href=\"#r{i}\">{}</a></li>",
                escape(&answer.report.name)
            );
        }
        out += "</ol></nav>\n";
    }
    for (i, answer) in answers.iter().enumerate() {
        section(&mut out, i, answer);
    }
    let _ = write!(
        out,
        "<footer>Every column adds up to its own rounded total, so the same figure can differ by one \
         unit of the last decimal between two tables. Made with CostCraft {} on {}.</footer>\
         </main></body></html>",
        env!("CARGO_PKG_VERSION"),
        &now()[..10]
    );
    out
}

fn section(out: &mut String, at: usize, answer: &Answer) {
    let name = escape(&answer.report.name);
    let _ = write!(out, "<section id=\"r{at}\"><h2>{name}</h2>");
    let notes = std::iter::once(("note", answer.report.note.as_str()))
        .chain(answer.filters.iter().map(|f| ("note", f.as_str())))
        .chain(answer.notes.iter().map(|n| ("note weak", n.as_str())))
        .filter(|(_, n)| !n.is_empty());
    for (class, note) in notes {
        let _ = write!(out, "<p class=\"{class}\">{}</p>", escape(note));
    }
    // An estimate for the fonts of the page. A little wide, so that names are cut, not overlap.
    let measure = |text: &str, size: f32| text.chars().count() as f32 * size * 0.56;
    if let Some(scene) = chart(answer, 920.0, &measure) {
        svg(out, &scene, &name);
    }
    out.push_str("<div class=\"wide\"><table><thead><tr>");
    let _ = write!(
        out,
        "<th scope=\"col\">{}</th>",
        escape(&answer.levels.join(" / "))
    );
    for column in answer.columns() {
        let _ = write!(out, "<th scope=\"col\">{}</th>", escape(&column));
    }
    out.push_str("</tr></thead><tbody>");
    let mut row = |name: &str, depth: usize, class: &str, cells: &[Decimal]| {
        let _ = write!(
            out,
            "<tr class=\"{class}\"><th scope=\"row\" class=\"d{depth}\">{}</th>",
            escape(name)
        );
        for figure in answer.figures(cells) {
            let plus = |up: bool| if up { "+" } else { "" };
            let (class, value) = match figure {
                Figure::Amount(a) if a.is_zero() => ("", "–".into()),
                Figure::Amount(a) => ("", grouped(a, answer.decimals)),
                Figure::Change(a) => {
                    let up = plus(!a.is_zero() && !a.is_negative());
                    ("", format!("{up}{}", grouped(a, answer.decimals)))
                }
                Figure::Share(share) => (" class=\"weak\"", percent(share)),
                Figure::Growth(share) => {
                    let up = plus(share.is_some_and(|s| s >= 0.0005));
                    (" class=\"weak\"", format!("{up}{}", percent(share)))
                }
            };
            let _ = write!(out, "<td{class}>{value}</td>");
        }
        out.push_str("</tr>");
    };
    for r in &answer.pivot.rows {
        let class = match (r.is_parent, &r.member.key) {
            (true, _) => "parent",
            (_, Key::Unallocated) => "stopped",
            _ => "",
        };
        row(&r.member.name, r.depth, class, &r.cells);
    }
    row("Total", 0, "total", &answer.pivot.totals);
    out.push_str("</tbody></table></div></section>\n");
}

const PAINTS: [(&str, Paint); 13] = [
    ("s0", Paint::Series(0)),
    ("s1", Paint::Series(1)),
    ("s2", Paint::Series(2)),
    ("s3", Paint::Series(3)),
    ("s4", Paint::Series(4)),
    ("s5", Paint::Series(5)),
    ("others", Paint::Others),
    ("stop", Paint::Stopped),
    ("before", Paint::Before),
    ("ink", Paint::Ink),
    ("weak", Paint::Weak),
    ("grid", Paint::Grid),
    ("axis", Paint::Axis),
];

fn svg(out: &mut String, scene: &Scene, name: &str) {
    let class = |paint: Paint| {
        let found = PAINTS.iter().find(|(_, p)| *p == paint);
        found.map_or("s5", |(name, _)| *name)
    };
    let _ = write!(
        out,
        "<svg viewBox=\"0 0 {:.0} {:.0}\" role=\"img\" aria-label=\"Chart of {name}. The table \
         below has its figures.\">",
        scene.width, scene.height
    );
    for mark in &scene.marks {
        let _ = match mark {
            Mark::Bar { rect, paint, round } => {
                let [x, y, w, h] = *rect;
                let r = if *round == 0 {
                    0.0
                } else {
                    4f32.min(w).min(h / 2.0)
                };
                let (right, inner) = (x + w, w - r);
                let path = if *round < 0 {
                    format!(
                        "M{right:.1} {y:.1}h{:.1}a{r:.1} {r:.1} 0 0 0 -{r:.1} {r:.1}v{:.1}\
                         a{r:.1} {r:.1} 0 0 0 {r:.1} {r:.1}h{inner:.1}z",
                        -inner,
                        h - 2.0 * r
                    )
                } else {
                    format!(
                        "M{x:.1} {y:.1}h{inner:.1}a{r:.1} {r:.1} 0 0 1 {r:.1} {r:.1}v{:.1}\
                         a{r:.1} {r:.1} 0 0 1 -{r:.1} {r:.1}h{:.1}z",
                        h - 2.0 * r,
                        -inner
                    )
                };
                write!(out, "<path class=\"f-{}\" d=\"{path}\"/>", class(*paint))
            }
            Mark::Line {
                points,
                paint,
                width,
            } => {
                let points: Vec<String> = points
                    .iter()
                    .map(|[x, y]| format!("{x:.1},{y:.1}"))
                    .collect();
                write!(
                    out,
                    "<polyline class=\"l-{}\" stroke-width=\"{width}\" points=\"{}\"/>",
                    class(*paint),
                    points.join(" ")
                )
            }
            Mark::Dot { at, radius, paint } => write!(
                out,
                "<circle class=\"dot f-{}\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"{}\"/>",
                class(*paint),
                at[0],
                at[1],
                radius + 1.0
            ),
            Mark::Text {
                at,
                text,
                size,
                align,
                paint,
            } => write!(
                out,
                "<text class=\"f-{}\" x=\"{:.1}\" y=\"{:.1}\" font-size=\"{size}\" \
                 text-anchor=\"{}\">{}</text>",
                class(*paint),
                at[0],
                // Digits and capitals are 0.7 of the size tall.
                at[1] + size * 0.35,
                match align {
                    Align::Left => "start",
                    Align::Center => "middle",
                    Align::Right => "end",
                },
                escape(text)
            ),
        };
    }
    // The first spot under the pointer is the one meant, and in SVG that is the last drawn.
    for spot in scene.spots.iter().rev() {
        let [x, y, w, h] = spot.rect;
        let _ = write!(
            out,
            "<rect class=\"spot\" x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\">\
             <title>{}</title></rect>",
            escape(&spot.text)
        );
    }
    out.push_str("</svg>");
}
