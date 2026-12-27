//! Delivered figures: rounded so that every table adds up (ADR 0005).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use costcraft_core::*;
use rust_xlsxwriter::{Format, FormatAlign, Workbook, XlsxError};

use crate::Error;
use crate::disk::{commit, commit_new, file_error, stage};

/// The longest text a workbook cell can hold is 32,767 characters.
pub(crate) const MAX_TEXT: usize = 32_000;
/// The ledger total of periods closed with a model that lacks a tier of the newest one.
const WITHOUT_TIER: &str = "Periods without this tier";

pub(crate) enum Cell {
    Text(String),
    Amount(Decimal),
    Count(usize),
    /// As a fraction of 1. Empty when it is a part of nothing.
    Share(Option<f64>),
}

pub(crate) struct Line {
    pub cells: Vec<Cell>,
    /// Totals and parents.
    pub bold: bool,
    /// Depth in the hierarchy, shown on the first cell.
    pub depth: usize,
}

pub(crate) struct Table {
    pub name: String,
    pub file: String,
    pub columns: Vec<String>,
    pub lines: Vec<Line>,
}

pub(crate) fn text(value: impl Into<String>) -> Cell {
    Cell::Text(value.into())
}

pub(crate) fn line(cells: Vec<Cell>) -> Line {
    Line {
        cells,
        bold: false,
        depth: 0,
    }
}

pub(crate) fn total(cells: Vec<Cell>) -> Line {
    Line {
        bold: true,
        ..line(cells)
    }
}

impl Table {
    pub fn new(name: &str, columns: &[&str], lines: Vec<Line>) -> Self {
        Self {
            name: name.into(),
            file: format!("{}.csv", slug(name)),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            lines,
        }
    }
}

pub(crate) fn slug(name: &str) -> String {
    let words = name.to_lowercase();
    let words: Vec<&str> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.join("-")
}

/// A name a workbook accepts, unlike the ones taken.
fn sheet_name(name: &str, taken: &mut BTreeSet<String>) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '[' | ']' | ':' | '*' | '?' | '/' | '\\' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_matches('\'').trim();
    // Excel counts UTF-16 units and keeps "History" for itself.
    let fitted = |suffix: &str| {
        let mut out = String::new();
        let room = 31 - suffix.len();
        for c in clean.chars() {
            if out.encode_utf16().count() + c.len_utf16() > room {
                break;
            }
            out.push(c);
        }
        out.trim_end_matches(['\'', ' ']).to_string() + suffix
    };
    let mut candidate = fitted("");
    let mut next = 2;
    while candidate.is_empty()
        || candidate.eq_ignore_ascii_case("history")
        || !taken.insert(candidate.to_lowercase())
    {
        candidate = fitted(&format!(" ({next})"));
        next += 1;
    }
    candidate
}

/// Charges and credits that reached each object of a tier from the previous one or the ledger.
///
/// By run, because an older closed period may have an object in another tier.
fn charges_and_credits(runs: &[&Run], tier: &str) -> BTreeMap<Id, (Decimal, Decimal)> {
    let mut out: BTreeMap<Id, (Decimal, Decimal)> = BTreeMap::new();
    for run in runs {
        for cell in &run.cells {
            let Place::Object(o) = cell.place else {
                continue;
            };
            let object = &run.objects[o as usize];
            if run.model.tiers[object.tier].id != tier {
                continue;
            }
            let sums = out.entry(object.id.clone()).or_default();
            if cell.negative {
                sums.1 += cell.from_before;
            } else {
                sums.0 += cell.from_before;
            }
        }
    }
    out
}

/// One tier with its hierarchy, and its delivered cost followed by the delivered `rest`: what
/// stopped before it, and the periods whose model lacks it.
///
/// Every column adds up to its own rounded total; parents are the sum of what is below them.
fn tier_table(
    runs: &[&Run],
    tier: &Tier,
    rest: [Decimal; 2],
    decimals: u8,
) -> (Table, [Decimal; 3]) {
    let rows = costcraft_core::tier_table(runs, &tier.id);
    let costs = tier_costs(runs, &tier.id);
    let signs = charges_and_credits(runs, &tier.id);
    const COST: usize = 4;
    // Each object's own cost: a parent has some when it had no children yet in an older period.
    let own: Vec<[Decimal; 7]> = rows
        .iter()
        .map(|row| {
            let (charges, credits) = signs.get(&row.id).copied().unwrap_or_default();
            let cost = costs.get(&row.id).copied().unwrap_or_default();
            [
                charges,
                credits,
                cost.from_peers,
                -cost.to_peers,
                cost.net(),
                cost.passed_on,
                cost.unallocated,
            ]
        })
        .collect();
    let mut before = Decimal::ZERO;
    let mut without = Decimal::ZERO;
    let mut totals = [Decimal::ZERO; 7];
    let mut figures = vec![[Decimal::ZERO; 7]; rows.len()];
    for (at, sum) in totals.iter_mut().enumerate() {
        let mut exact: Vec<Decimal> = own.iter().map(|figures| figures[at]).collect();
        if at == COST {
            // Rounded together, so that the tier adds up to the ledger total.
            exact.extend(rest);
        }
        let (_, delivered) = deliver(&exact, decimals);
        if at == COST {
            before = delivered[rows.len()];
            without = delivered[rows.len() + 1];
        }
        for (row, part) in delivered.into_iter().take(rows.len()).enumerate() {
            figures[row][at] += part;
            *sum += part;
            // Parents come before their children: the nearest row of a lower depth is the parent.
            let mut depth = rows[row].depth;
            for above in (0..row).rev() {
                if depth == 0 {
                    break;
                }
                if rows[above].depth < depth {
                    depth = rows[above].depth;
                    figures[above][at] += part;
                }
            }
        }
    }
    let mut lines: Vec<Line> = rows
        .iter()
        .zip(&figures)
        .map(|(row, figures)| {
            let kind = match (row.is_parent, row.pass_through) {
                (true, _) => "group",
                (_, true) => "pass-through",
                _ => "",
            };
            let mut cells = vec![
                text(&row.name),
                text(&row.id),
                text(kind),
                Cell::Count(row.depth + 1),
            ];
            cells.extend(figures.map(Cell::Amount));
            Line {
                cells,
                bold: row.is_parent,
                depth: row.depth,
            }
        })
        .collect();
    let mut sum = vec![text("Total of the tier"), text(""), text(""), text("")];
    sum.extend(totals.map(Cell::Amount));
    lines.push(total(sum));
    let below = [
        Some(("Unallocated before this tier", before)),
        (!rest[1].is_zero()).then_some((WITHOUT_TIER, without)),
        Some(("Ledger total", totals[COST] + before + without)),
    ];
    for (name, amount) in below.into_iter().flatten() {
        let mut cells = vec![text(name)];
        cells.extend((1..4 + COST).map(|_| text("")));
        cells.extend([Cell::Amount(amount), text(""), text("")]);
        lines.push(total(cells));
    }
    let table = Table::new(
        &tier.name,
        &[
            "Name",
            "Id",
            "Kind",
            "Level",
            "Charges",
            "Credits",
            "From peers",
            "To peers",
            "Cost",
            "Passed on",
            "Unallocated",
        ],
        lines,
    );
    (table, [totals[COST], before, without])
}

fn reconciliation_table(rows: &[TierRow], tiers: &[[Decimal; 3]], decimals: u8) -> Table {
    // Only a range over a period closed with other tiers has this column.
    let other_models = rows.iter().any(|r| !r.without_tier.is_zero());
    let lines = rows.iter().enumerate().map(|(at, row)| {
        let [arrived, before, without] = match at.checked_sub(1) {
            Some(tier) => tiers[tier],
            None => [row.arrived.round(decimals), Decimal::ZERO, Decimal::ZERO],
        };
        // The larger side takes a cent of rounding, if there is one.
        let (charges, credits) = if row.charges.abs() >= row.credits.abs() {
            let credits = row.credits.round(decimals);
            (arrived - credits, credits)
        } else {
            let charges = row.charges.round(decimals);
            (charges, arrived - charges)
        };
        let mut cells = vec![text(&row.name)];
        cells.extend([charges, credits, arrived, before].map(Cell::Amount));
        cells.extend(other_models.then_some(Cell::Amount(without)));
        cells.push(Cell::Amount(arrived + before + without));
        cells.push(Cell::Amount(row.pass_through.round(decimals)));
        line(cells)
    });
    let mut columns = vec![
        "Tier",
        "Charges",
        "Credits",
        "Arrived",
        "Unallocated before",
    ];
    columns.extend(other_models.then_some(WITHOUT_TIER));
    columns.extend(["Ledger total", "Of which pass-through"]);
    Table::new("Reconciliation", &columns, lines.collect())
}

/// `lines` with a delivered amount at the end of each, and the total below.
fn with_total(lines: Vec<Vec<Cell>>, exact: &[Decimal], decimals: u8) -> Vec<Line> {
    let (sum, delivered) = deliver(exact, decimals);
    let width = lines.first().map_or(0, Vec::len);
    let mut out: Vec<Line> = lines
        .into_iter()
        .zip(delivered)
        .map(|(mut cells, amount)| {
            cells.push(Cell::Amount(amount));
            line(cells)
        })
        .collect();
    if width > 0 {
        let mut cells = vec![text("Total")];
        cells.extend((1..width).map(|_| text("")));
        cells.push(Cell::Amount(sum));
        out.push(total(cells));
    }
    out
}

fn unallocated(runs: &[&Run], model: &Model, decimals: u8) -> Table {
    let rows = unallocated_table(runs);
    let exact: Vec<Decimal> = rows.iter().map(|r| r.amount).collect();
    let cells = rows.into_iter().map(|r| {
        let tier = r
            .tier
            .as_deref()
            .map_or("Ledger", |id| tier_name(model, id));
        vec![
            text(tier),
            text(r.object_name),
            text(r.object.unwrap_or_default()),
            text(r.reason.label()),
            text(r.rule_name),
            text(r.detail),
        ]
    });
    Table::new(
        "Unallocated",
        &[
            "Stopped in",
            "Cost object",
            "Id",
            "Reason",
            "Rule",
            "Detail",
            "Amount",
        ],
        with_total(cells.collect(), &exact, decimals),
    )
}

fn moves_table(runs: &[&Run], decimals: u8) -> Table {
    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    for run in runs {
        names.extend(
            run.model
                .objects
                .values()
                .map(|o| (o.id.as_str(), o.name.as_str())),
        );
    }
    let name = |id: &str| text(names.get(id).copied().unwrap_or(id));
    let rows = moves(runs);
    let exact: Vec<Decimal> = rows.iter().map(|r| r.amount).collect();
    let cells = rows.iter().map(|r| {
        let from = r.from.as_deref();
        vec![
            from.map_or(text("Ledger"), name),
            text(from.unwrap_or("")),
            name(&r.to),
            text(&r.to),
        ]
    });
    Table::new(
        "Moves",
        &["From", "From id", "To", "To id", "Amount"],
        with_total(cells.collect(), &exact, decimals),
    )
}

fn rules_table(runs: &[&Run], model: &Model, decimals: u8) -> Table {
    let rows = rule_table(runs);
    let (moved, moves) = deliver(&rows.iter().map(|r| r.moved).collect::<Vec<_>>(), decimals);
    let (stopped, stops) = deliver(
        &rows.iter().map(|r| r.unallocated).collect::<Vec<_>>(),
        decimals,
    );
    let warnings = rows.iter().map(|r| r.warnings).sum();
    let mut lines: Vec<Line> = rows
        .iter()
        .zip(moves.into_iter().zip(stops))
        .map(|(r, (moved, stopped))| {
            line(vec![
                text(&r.name),
                text(&r.id),
                text(tier_name(model, &r.tier)),
                Cell::Count(r.warnings),
                Cell::Amount(moved),
                Cell::Amount(stopped),
            ])
        })
        .collect();
    lines.push(total(vec![
        text("Total"),
        text(""),
        text(""),
        Cell::Count(warnings),
        Cell::Amount(moved),
        Cell::Amount(stopped),
    ]));
    Table::new(
        "Rules",
        &[
            "Rule",
            "Id",
            "From tier",
            "Warnings",
            "Moved",
            "Unallocated",
        ],
        lines,
    )
}

fn warnings_table(runs: &[&Run]) -> Table {
    let mut lines = Vec::new();
    for run in runs {
        for w in &run.warnings {
            let missing: Vec<&str> = w.missing.iter().map(|o| run.object_name(*o)).collect();
            lines.push(line(vec![
                text(run.key.period.to_string()),
                text(run.rule_name(RuleRef::Allocation(w.rule))),
                text(w.object.map_or("", |o| run.object_name(o))),
                text(w.reason.label()),
                text(missing.join(", ")),
                text(&w.detail),
            ]));
        }
    }
    Table::new(
        "Warnings",
        &[
            "Period",
            "Rule",
            "Cost object",
            "Reason",
            "Without a value",
            "Detail",
        ],
        lines,
    )
}

fn about(runs: &[&Run], model: &Model) -> Table {
    let mut facts = vec![
        ("Model", model.settings.name.clone()),
        ("Currency", model.settings.currency.clone()),
        ("Decimals", model.settings.decimals.to_string()),
    ];
    for run in runs {
        let RunKey {
            version,
            period,
            scenario,
        } = &run.key;
        let scenario = scenario
            .as_ref()
            .map_or(String::new(), |s| format!(", scenario {s}"));
        facts.push(("Calculated", format!("{version} {period}{scenario}")));
    }
    facts.push((
        "Rounding",
        "Every table adds up to its own rounded total. The same figure can differ by one unit \
         of the last decimal between two tables."
            .into(),
    ));
    facts.push((
        "Made with",
        format!("CostCraft {}", env!("CARGO_PKG_VERSION")),
    ));
    let lines = facts
        .into_iter()
        .map(|(name, value)| line(vec![text(name), text(value)]));
    Table::new("About", &["Item", "Value"], lines.collect())
}

fn tier_name<'a>(model: &'a Model, id: &'a str) -> &'a str {
    model
        .tiers
        .iter()
        .find(|t| t.id == id)
        .map_or(id, |t| &t.name)
}

fn tables(runs: &[&Run]) -> Result<Vec<Table>, Error> {
    let Some(newest) = runs.last() else {
        return Err(costcraft_core::Error::invalid("there is nothing to export").into());
    };
    let model = &*newest.model;
    let decimals = model.settings.decimals;
    let rows = reconciliation(runs);
    let mut tiers = Vec::new();
    let mut totals = Vec::new();
    for (at, (tier, row)) in model.tiers.iter().zip(rows.iter().skip(1)).enumerate() {
        let (mut table, figures) = tier_table(
            runs,
            tier,
            [row.unallocated_before, row.without_tier],
            decimals,
        );
        table.file = format!("tier-{}-{}.csv", at + 1, slug(&tier.name));
        tiers.push(table);
        totals.push(figures);
    }
    let mut out = vec![reconciliation_table(&rows, &totals, decimals)];
    out.extend(tiers);
    out.extend([
        unallocated(runs, model, decimals),
        moves_table(runs, decimals),
        rules_table(runs, model, decimals),
        warnings_table(runs),
        about(runs, model),
    ]);
    Ok(out)
}

/// A workbook with the reconciliation, one sheet per tier, unallocated cost, moves and rules.
pub fn export_xlsx(runs: &[&Run], path: &Path) -> Result<(), Error> {
    let tables = tables(runs)?;
    let decimals = runs.last().map_or(2, |r| r.model.settings.decimals);
    let mut book = workbook(&tables, decimals).map_err(|e| unwritten(path, e))?;
    let (temp, ()) = stage(path, |out| {
        book.save_to_writer(out).map_err(|e| unwritten(path, e))
    })?;
    commit(temp, path)
}

pub(crate) fn unwritten(path: &Path, e: XlsxError) -> Error {
    match e {
        XlsxError::IoError(e) => file_error(path)(e),
        e => Error::Format(format!("{} could not be written: {e}", path.display())),
    }
}

pub(crate) fn workbook(tables: &[Table], decimals: u8) -> Result<Workbook, XlsxError> {
    let mut pattern = "#,##0".to_string();
    if decimals > 0 {
        pattern += ".";
        pattern += &"0".repeat(decimals.into());
    }
    let plain = Format::new();
    let bold = Format::new().set_bold();
    let mut taken = BTreeSet::new();
    let mut book = Workbook::new();
    for table in tables {
        let sheet = book.add_worksheet();
        sheet.set_name(sheet_name(&table.name, &mut taken))?;
        sheet.set_freeze_panes(1, 0)?;
        sheet.set_landscape().set_print_fit_to_pages(1, 0);
        let mut widths: Vec<usize> = table.columns.iter().map(|c| c.chars().count()).collect();
        for (column, name) in (0u16..).zip(&table.columns) {
            // Above figures, on their side.
            let first = table
                .lines
                .first()
                .and_then(|l| l.cells.get(usize::from(column)));
            let head = match first {
                None | Some(Cell::Text(_)) => bold.clone(),
                _ => bold.clone().set_align(FormatAlign::Right),
            };
            sheet.write_string_with_format(0, column, name, &head)?;
        }
        for (row, line) in (1u32..).zip(&table.lines) {
            let base = if line.bold { &bold } else { &plain };
            let indent = u8::try_from(line.depth).unwrap_or(u8::MAX).min(15);
            for (at, cell) in line.cells.iter().enumerate() {
                let column = at as u16;
                let width = match cell {
                    Cell::Text(value) => {
                        let value: String = value.chars().take(MAX_TEXT).collect();
                        let format = if at == 0 && indent > 0 {
                            base.clone().set_indent(indent)
                        } else {
                            base.clone()
                        };
                        sheet.write_string_with_format(row, column, &value, &format)?;
                        value.chars().count() + usize::from(indent)
                    }
                    Cell::Amount(amount) => {
                        let value = amount.to_fixed(decimals);
                        let number: f64 = value.parse().unwrap_or(f64::NAN);
                        let format = base.clone().set_num_format(&pattern);
                        sheet.write_number_with_format(row, column, number, &format)?;
                        value.len() + value.len() / 3
                    }
                    Cell::Share(None) => 0,
                    Cell::Share(Some(share)) => {
                        let format = base.clone().set_num_format("0.0%");
                        sheet.write_number_with_format(row, column, *share, &format)?;
                        7
                    }
                    Cell::Count(count) => {
                        sheet.write_number_with_format(row, column, *count as f64, base)?;
                        6
                    }
                };
                widths[at] = widths[at].max(width);
            }
        }
        for (column, width) in (0u16..).zip(widths) {
            sheet.set_column_width(column, (width + 2).min(60) as f64)?;
        }
    }
    Ok(book)
}

/// The same tables as CSV files in a folder, which must be empty or new. Returns their names.
///
/// After a failure none of the new files stays: half an export would look like a whole one.
pub fn export_csv(runs: &[&Run], folder: &Path) -> Result<Vec<String>, Error> {
    let tables = tables(runs)?;
    let decimals = runs.last().map_or(2, |r| r.model.settings.decimals);
    match folder.read_dir() {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(file_error(folder)(ErrorKind::DirectoryNotEmpty.into()));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(file_error(folder)(e)),
    }
    let new_folders: Vec<&Path> = folder.ancestors().take_while(|f| !f.exists()).collect();
    let mut written = Vec::new();
    let result = write_folder(&tables, decimals, folder, &mut written);
    if result.is_err() {
        // What cannot be removed is not worth hiding the first error for.
        for path in written {
            let _ = std::fs::remove_file(path);
        }
        for created in new_folders {
            let _ = std::fs::remove_dir(created);
        }
    }
    result.map(|()| tables.into_iter().map(|t| t.file).collect())
}

fn write_folder(
    tables: &[Table],
    decimals: u8,
    folder: &Path,
    written: &mut Vec<PathBuf>,
) -> Result<(), Error> {
    std::fs::create_dir_all(folder).map_err(file_error(folder))?;
    let mut staged = Vec::new();
    for table in tables {
        let path = folder.join(&table.file);
        let (temp, ()) = stage(&path, |out| {
            write_csv(table, decimals, out).map_err(file_error(&path))
        })?;
        staged.push((temp, path));
    }
    for (temp, path) in staged {
        commit_new(temp, &path)?;
        written.push(path);
    }
    Ok(())
}

pub(crate) fn write_csv(table: &Table, decimals: u8, out: impl Write) -> std::io::Result<()> {
    // Quotes every text, those with a semicolon too.
    let mut csv = csv::WriterBuilder::new()
        .quote_style(csv::QuoteStyle::NonNumeric)
        .from_writer(out);
    csv.write_record(table.columns.iter().map(|c| inert(c)))?;
    for line in &table.lines {
        csv.write_record(line.cells.iter().map(|cell| match cell {
            Cell::Text(value) => inert(value),
            Cell::Amount(amount) => amount.to_fixed(decimals),
            Cell::Count(count) => count.to_string(),
            Cell::Share(share) => share.map_or(String::new(), |s| format!("{s:.6}")),
        }))?;
    }
    csv.flush()
}

/// Text that a spreadsheet will not run as a formula when it opens the CSV file.
///
/// Where the comma is the decimal mark, Excel splits the file at semicolons and does not see the
/// quotation marks that follow a comma, so a formula can also start in the middle of a value.
fn inert(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 1);
    let mut at_start = true;
    for c in value.chars() {
        if at_start && matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r') {
            out.push('\'');
        }
        at_start = matches!(c, ';' | '\t' | '\r' | '\n') || (at_start && c == '"');
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_names_are_accepted_and_unique() {
        let mut taken = BTreeSet::new();
        let long = "Applications and shared services of the group";
        for (name, expected) in [
            ("Towers", "Towers"),
            ("towers", "towers (2)"),
            ("A/B [x]", "A B  x"),
            ("'quoted'", "quoted"),
            ("", " (2)"),
            ("History", "History (2)"),
            (long, "Applications and shared service"),
            (long, "Applications and shared ser (2)"),
        ] {
            let found = sheet_name(name, &mut taken);
            assert_eq!(found, expected);
            assert!(found.encode_utf16().count() <= 31);
        }
    }
}
