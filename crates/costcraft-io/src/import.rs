//! Bringing in ledger lines, metrics, cost objects and taxonomies (ADR 0009).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use calamine::Reader;
use costcraft_core::*;
use sha2::{Digest, Sha256};

use crate::Error;
use crate::disk::read_capped;
use crate::native::hex;
use crate::table::{
    Cell, Content, Row, check_symbol, is_workbook, open_workbook, parse_number, parse_period,
    quoted,
};

const MAX_FILE: u64 = 1 << 30;
/// Rows shown below the header.
const SAMPLE_ROWS: usize = 20;
/// Rows looked at to find the header and the separator.
const LAYOUT_ROWS: usize = 50;

/// A file read into memory, with its hash.
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub file_name: String,
    pub sha256: String,
    pub(crate) bytes: Vec<u8>,
}

/// What kind of content to look for when guessing a mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guess {
    Ledger,
    Metrics,
}

/// What a file looks like, to propose a mapping. Nothing here is applied without the user.
#[derive(Debug, Clone)]
pub struct Inspection {
    pub format: TextFormat,
    /// Sheets of a workbook; empty for text files.
    pub sheets: Vec<String>,
    pub headers: Vec<String>,
    /// The first rows below the header.
    pub sample: Vec<Vec<String>>,
    pub content: ImportContent,
    /// What the file does not settle, such as whether 03/04 is March or April.
    pub questions: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Leave out rows that cannot be read, and record them, instead of refusing the file.
    pub skip_unreadable: bool,
    /// The import is refused unless the amounts (ledger) or values (metrics) add up to this.
    pub control_total: Option<Decimal>,
    /// Ledger: first remove earlier imports of the same source in the periods of this file.
    /// Metrics: drop the values that this file does not list, for its metrics and periods.
    pub replace: bool,
}

/// Commands that carry out an import, and what the user should see before applying them.
#[derive(Debug, Clone)]
pub struct Imported {
    pub commands: Vec<Command>,
    pub rows: usize,
    pub rejected: Vec<Reject>,
    pub periods: Vec<Period>,
    /// Ledger: total by currency. Metrics: total by metric.
    pub totals: BTreeMap<String, Decimal>,
    /// Values with more than twelve decimals, which were rounded there.
    pub rounded: usize,
}

pub fn read_source(path: &Path) -> Result<SourceFile, Error> {
    let bytes = read_capped(path, MAX_FILE)?;
    Ok(SourceFile {
        file_name: path
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        sha256: hex(Sha256::new().chain_update(&bytes)),
        bytes,
    })
}

fn refuse<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error::Import(message.into()))
}

// What a file looks like.

const AMOUNT: &[&str] = &[
    "amount",
    "importo",
    "net amount",
    "importo netto",
    "cost",
    "costo",
    "value",
    "valore",
    "total",
    "totale",
    "betrag",
];
const DEBIT: &[&str] = &["debit", "dare", "addebito"];
const CREDIT: &[&str] = &["credit", "avere", "accredito"];
const CURRENCY: &[&str] = &["currency", "divisa", "valuta", "currency code", "ccy"];
const PERIOD: &[&str] = &[
    "period",
    "periodo",
    "posting date",
    "data registrazione",
    "data contabile",
    "date",
    "data",
    "month",
    "mese",
];
const METRIC: &[&str] = &[
    "metric",
    "metrica",
    "driver",
    "indicator",
    "indicatore",
    "kpi",
];
const OBJECT: &[&str] = &[
    "object",
    "cost object",
    "oggetto",
    "source",
    "application",
    "applicazione",
    "id",
    "name",
    "nome",
];
const TO: &[&str] = &["to", "second object", "target", "destinazione"];
const VALUE: &[&str] = &[
    "value",
    "valore",
    "quantity",
    "quantità",
    "amount",
    "importo",
];
/// Names that mean the same dimension.
const DIMENSIONS: &[&[&str]] = &[
    &[
        "account",
        "gl account",
        "account number",
        "conto",
        "conto contabile",
    ],
    &[
        "cost centre",
        "cost center",
        "centro di costo",
        "cdc",
        "department",
        "reparto",
    ],
    &[
        "vendor",
        "supplier",
        "vendor name",
        "supplier name",
        "fornitore",
        "ragione sociale",
    ],
    &[
        "description",
        "text",
        "descrizione",
        "causale",
        "testo",
        "note",
    ],
    &[
        "application",
        "app",
        "app tag",
        "applicazione",
        "applicativo",
    ],
    &["site", "location", "sede", "sito", "stabilimento"],
    &["project", "progetto", "commessa"],
    &["owner", "responsabile"],
];

/// Lower case words with single blanks: `Cost_Centre` and `cost centre` are the same header.
fn normal(text: &str) -> String {
    let words = text.to_lowercase();
    let words: Vec<&str> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    words.join(" ")
}

/// Picks columns by their header, each at most once.
struct Headers<'a> {
    names: &'a [String],
    normal: Vec<String>,
    used: BTreeSet<usize>,
    questions: Vec<String>,
}

impl Headers<'_> {
    /// Columns named by the first of `names` that any column has, or that start with one.
    fn like(&self, names: &[&str]) -> Vec<usize> {
        let find = |test: &dyn Fn(&str, &str) -> bool| {
            names.iter().find_map(|name| {
                let found: Vec<usize> = (0..self.normal.len())
                    .filter(|at| !self.used.contains(at) && test(&self.normal[*at], name))
                    .collect();
                (!found.is_empty()).then_some(found)
            })
        };
        find(&|header, name| header == name)
            .or_else(|| {
                find(&|header, name| {
                    header
                        .strip_prefix(name)
                        .is_some_and(|r| r.starts_with(' '))
                })
            })
            .unwrap_or_default()
    }

    fn take(&mut self, names: &[&str]) -> Option<String> {
        let at = *self.like(names).first()?;
        self.used.insert(at);
        Some(self.names[at].clone())
    }

    /// Like `take`, and asks when no column or several fit.
    fn take_or_ask(&mut self, what: &str, names: &[&str]) -> Option<String> {
        let found = self.like(names);
        let taken = self.take(names);
        match (&taken, found.len()) {
            (None, _) => self
                .questions
                .push(format!("No column looks like the {what}. Which one is it?")),
            (Some(taken), 2..) => {
                let all: Vec<String> = found.iter().map(|at| self.names[*at].clone()).collect();
                self.questions.push(format!(
                    "Several columns could be the {what}: {}. Is \"{taken}\" the right one?",
                    quoted(&all)
                ));
            }
            _ => {}
        }
        taken
    }
}

fn ledger_content(h: &mut Headers, model: &Model) -> ImportContent {
    let debit_credit = match (h.like(DEBIT).first(), h.like(CREDIT).first()) {
        (Some(_), Some(_)) => h.take(DEBIT).zip(h.take(CREDIT)),
        _ => None,
    };
    let amount = match debit_credit {
        Some((debit, credit)) => AmountColumns::DebitCredit { debit, credit },
        None => AmountColumns::Signed(h.take_or_ask("amount", AMOUNT).unwrap_or_default()),
    };
    let currency = h.take(CURRENCY).map_or_else(
        || {
            let own = model.settings.currency.clone();
            h.questions.push(format!(
                "No column holds a currency. Is every amount in {own}?"
            ));
            Input::Fixed(own)
        },
        Input::Column,
    );
    let period = h
        .take_or_ask("date or period", PERIOD)
        .map_or(Input::Fixed(String::new()), Input::Column);
    let mut dimensions = BTreeMap::new();
    for d in &model.dimensions {
        let own = [normal(&d.id), normal(&d.name)];
        let mut names: Vec<&str> = own.iter().map(String::as_str).collect();
        for group in DIMENSIONS {
            if group.iter().any(|name| own.iter().any(|o| o == name)) {
                names.extend(*group);
            }
        }
        if let Some(column) = h.take(&names) {
            dimensions.insert(d.id.clone(), column);
        }
    }
    ImportContent::Ledger {
        amount,
        currency,
        period,
        dimensions,
    }
}

fn metrics_content(h: &mut Headers) -> ImportContent {
    let fixed = || Input::Fixed(String::new());
    ImportContent::Metrics {
        metric: h
            .take_or_ask("metric", METRIC)
            .map_or_else(fixed, Input::Column),
        period: h
            .take_or_ask("date or period", PERIOD)
            .map_or_else(fixed, Input::Column),
        to: h.take(TO),
        value: h.take_or_ask("value", VALUE).unwrap_or_default(),
        object: h.take_or_ask("cost object", OBJECT).unwrap_or_default(),
    }
}

/// Reads one row at a time until `limit` rows.
fn first_rows(
    content: &Content,
    format: &TextFormat,
    limit: usize,
) -> Result<Vec<(u32, Vec<String>)>, Error> {
    let mut rows = Vec::new();
    content.each_row(format, |number, row| {
        rows.push((number, row.texts()));
        Ok(if rows.len() < limit {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        })
    })?;
    Ok(rows)
}

fn looks_like_data(text: &str) -> bool {
    [DecimalMark::Point, DecimalMark::Comma]
        .into_iter()
        .any(|mark| parse_number(text, mark).is_ok())
        || [DateOrder::DayFirst, DateOrder::MonthFirst]
            .into_iter()
            .any(|order| parse_period(text, order).is_ok())
}

/// Encoding, separator and header row, as far as the file shows them.
fn detect_layout(file: &SourceFile, questions: &mut Vec<String>) -> Result<TextFormat, Error> {
    let mut format = TextFormat::default();
    let workbook = is_workbook(&file.bytes);
    if !workbook && std::str::from_utf8(&file.bytes).is_err() {
        format.encoding = Encoding::Windows1252;
    }
    let mut content = Content::load(&file.bytes, &format)?;
    let mut rows = Vec::new();
    if let Content::Text(text) = &content
        && format.encoding == Encoding::Windows1252
        && ["Ã", "â€"].iter().any(|garbled| text.contains(garbled))
    {
        questions.push(
            "Parts of the file are UTF-8 and others are not. Do the accents look right?".into(),
        );
    }
    if workbook {
        rows = first_rows(&content, &format, LAYOUT_ROWS)?;
        // Skips a cover sheet without contents.
        let mut others = open_workbook(&file.bytes)?
            .sheet_names()
            .into_iter()
            .skip(1);
        while rows.is_empty()
            && let Some(sheet) = others.next()
        {
            format.sheet = Some(sheet);
            content = Content::load(&file.bytes, &format)?;
            rows = first_rows(&content, &format, LAYOUT_ROWS)?;
        }
    } else {
        let mut best = (0, 1);
        for delimiter in [',', ';', '\t', '|'] {
            let candidate = TextFormat {
                delimiter,
                ..format.clone()
            };
            // A wrong separator can make a quotation mark look unclosed.
            let Ok(found) = first_rows(&content, &candidate, LAYOUT_ROWS) else {
                continue;
            };
            let mut widths: BTreeMap<usize, usize> = BTreeMap::new();
            for (_, row) in found.iter().filter(|(_, row)| row.len() > 1) {
                *widths.entry(row.len()).or_default() += 1;
            }
            let score = widths.into_iter().map(|(width, n)| (n, width)).max();
            if let Some(score) = score.filter(|s| *s > best) {
                (best, format.delimiter, rows) = (score, delimiter, found);
            }
        }
        if rows.is_empty() {
            questions
                .push("The file seems to have a single column. What separates the columns?".into());
            rows = first_rows(&content, &format, LAYOUT_ROWS)?;
        }
    }
    let filled = |row: &[String]| row.iter().filter(|t| !t.is_empty()).count();
    let widest = rows.iter().map(|(_, row)| filled(row)).max().unwrap_or(0);
    // Titles above the header fill one or two cells.
    let mut full = rows.iter().filter(|(_, row)| filled(row) * 5 >= widest * 3);
    let first = full.next();
    let header = first
        .into_iter()
        .chain(full)
        .find(|(_, row)| !row.iter().any(|t| looks_like_data(t)));
    if header.is_none() && first.is_some() {
        questions
            .push("The first row looks like data. Is there a row with the column names?".into());
    }
    format.skip_rows = header
        .or(first)
        .map_or(0, |(number, _)| *number as usize - 1);
    Ok(format)
}

/// How often the texts of a file can only be read one way, the other way, or both.
#[derive(Default)]
struct Evidence {
    first: usize,
    second: usize,
    /// Read the same both ways.
    same: usize,
    unclear: Option<String>,
}

impl Evidence {
    fn add<T: PartialEq>(&mut self, text: &str, first: Option<T>, second: Option<T>) {
        match (first, second) {
            (Some(a), Some(b)) if a != b => {
                self.unclear.get_or_insert_with(|| text.to_string());
            }
            (Some(_), None) => self.first += 1,
            (None, Some(_)) => self.second += 1,
            (Some(_), Some(_)) => self.same += 1,
            (None, None) => {}
        }
    }
}

/// Fills in the decimal mark and the date order, and asks when the file does not settle them.
fn detect_notation(
    content: &Content,
    format: &mut TextFormat,
    header: &[String],
    mapping: &ImportContent,
    questions: &mut Vec<String>,
) -> Result<(), Error> {
    let column = |name: &String| header.iter().position(|h| h == name);
    let (numbers, dates): (Vec<Option<usize>>, &Input) = match mapping {
        ImportContent::Ledger { amount, period, .. } => (
            match amount {
                AmountColumns::Signed(name) => vec![column(name)],
                AmountColumns::DebitCredit { debit, credit } => vec![column(debit), column(credit)],
            },
            period,
        ),
        ImportContent::Metrics { value, period, .. } => (vec![column(value)], period),
    };
    let dates = match dates {
        Input::Column(name) => column(name),
        Input::Fixed(_) => None,
    };
    let mut numbers: Vec<usize> = numbers.into_iter().flatten().collect();
    if numbers.is_empty() {
        // The user will choose the column; any number tells how this file writes them.
        numbers = (0..header.len()).filter(|at| Some(*at) != dates).collect();
    }
    let credit = match mapping {
        ImportContent::Ledger {
            amount: AmountColumns::DebitCredit { credit, .. },
            ..
        } => column(credit).map(|at| (at, credit)),
        _ => None,
    };
    let mut negative = None;
    let (mut marks, mut orders) = (Evidence::default(), Evidence::default());
    content.each_line(format, header, |number, row, _| {
        // Only text is in doubt: a workbook stores numbers and dates as such.
        let text = |at: usize| match row.cell(at) {
            Cell::Text(text) if !text.is_empty() => Some(text),
            _ => None,
        };
        for text in numbers.iter().filter_map(|at| text(*at)) {
            let read = |mark| parse_number(&text, mark).ok();
            marks.add(&text, read(DecimalMark::Point), read(DecimalMark::Comma));
        }
        if let Some(text) = dates.and_then(text) {
            let read = |order| parse_period(&text, order).ok();
            let (day, month) = (read(DateOrder::DayFirst), read(DateOrder::MonthFirst));
            // A date that starts with the year reads the same in every order; 01/01/2026 does not.
            if day.is_some() && day == month && read(DateOrder::YearFirst).is_none() {
                orders.unclear.get_or_insert_with(|| text.to_string());
            }
            orders.add(&text, day, month);
        }
        if negative.is_none()
            && let Some((at, name)) = credit
        {
            negative = [DecimalMark::Point, DecimalMark::Comma]
                .into_iter()
                .find_map(|mark| row.cell(at).number(mark).ok().flatten())
                .filter(|(value, _)| value.is_negative())
                .map(|_| (name, row.cell(at).text().into_owned(), number));
        }
        ControlFlow::Continue(())
    })?;
    if let Some((name, value, row)) = negative {
        questions.push(format!(
            "\"{name}\" has negative credits, such as {value} in row {row}. They will add to the \
             cost, as the reversal of a credit does. Is that right?"
        ));
    }

    // Decimal commas come with semicolons, because the comma is taken.
    let guess = if format.delimiter == ';' {
        DecimalMark::Comma
    } else {
        DecimalMark::Point
    };
    format.decimal_mark = match (marks.first, marks.second) {
        (0, 0) => guess,
        (point, comma) if point >= comma => DecimalMark::Point,
        _ => DecimalMark::Comma,
    };
    if marks.first > 0 && marks.second > 0 {
        questions.push(
            "Some numbers have a decimal point and others a decimal comma. Which one is right?"
                .into(),
        );
    } else if let (0, 0, Some(text)) = (marks.first, marks.second, &marks.unclear) {
        questions.push(format!(
            "Is \"{text}\" more than a thousand, or a number with three decimals?"
        ));
    } else if marks.first + marks.second == 0 && marks.same > 0 {
        questions.push(
            "No number shows the decimal mark. Does this source write a decimal point or a \
             decimal comma?"
                .into(),
        );
    }
    format.dates = match (orders.first, orders.second, &orders.unclear) {
        (0, 0, None) => DateOrder::YearFirst,
        (day, month, _) if day >= month => DateOrder::DayFirst,
        _ => DateOrder::MonthFirst,
    };
    if orders.first > 0 && orders.second > 0 {
        questions.push(
            "Some dates start with the day and others with the month. Which one is right?".into(),
        );
    } else if let (0, 0, Some(text)) = (orders.first, orders.second, &orders.unclear) {
        questions.push(format!(
            "Does \"{text}\" start with the day or with the month?"
        ));
    }
    Ok(())
}

/// Looks at a file. `format` overrides what would be detected, once the user has answered.
pub fn inspect(
    file: &SourceFile,
    guess: Guess,
    model: &Model,
    format: Option<&TextFormat>,
) -> Result<Inspection, Error> {
    let mut questions = Vec::new();
    let sheets = if is_workbook(&file.bytes) {
        open_workbook(&file.bytes)?.sheet_names()
    } else {
        vec![]
    };
    let mut detected = match format {
        Some(format) => format.clone(),
        None => detect_layout(file, &mut questions)?,
    };
    if format.is_none() && sheets.len() > 1 {
        questions.push(format!(
            "The workbook has the sheets {}. Is \"{}\" the one to read?",
            quoted(&sheets),
            detected.sheet.as_ref().unwrap_or(&sheets[0])
        ));
    }
    let content = Content::load(&file.bytes, &detected)?;
    let header = content.header(&detected)?;
    let mut sample = first_rows(&content, &detected, SAMPLE_ROWS + 1)?;
    sample.remove(0);

    let mut h = Headers {
        names: &header,
        normal: header.iter().map(|name| normal(name)).collect(),
        used: BTreeSet::new(),
        questions: vec![],
    };
    let mapping = match guess {
        Guess::Ledger => ledger_content(&mut h, model),
        Guess::Metrics => metrics_content(&mut h),
    };
    questions.append(&mut h.questions);
    if format.is_none() {
        let blank = content.width(&detected, &header)? - header.len();
        if blank > 0 {
            questions.push(format!(
                "Every row has {blank} more columns than the header, all blank. Is every value \
                 below its own column name?"
            ));
        }
        detect_notation(&content, &mut detected, &header, &mapping, &mut questions)?;
    }
    Ok(Inspection {
        format: detected,
        sheets,
        headers: header,
        sample: sample.into_iter().map(|(_, row)| row).collect(),
        content: mapping,
        questions,
    })
}

// Reading a file through a profile.

/// The position of the only column with this name.
fn find_column(headers: &[String], name: &str) -> Result<usize, Error> {
    if name.trim().is_empty() {
        return refuse("a column that the import needs has not been chosen");
    }
    let mut found = (0..headers.len()).filter(|at| fold(&headers[*at]) == fold(name));
    match (found.next(), found.next()) {
        (Some(at), None) => Ok(at),
        (None, _) => refuse(format!(
            "the file has no column \"{name}\"; it has {}",
            quoted(headers)
        )),
        (Some(_), Some(_)) => refuse(format!("the file has two columns \"{name}\"")),
    }
}

/// Where a value of every row comes from.
enum Origin<T> {
    Column(usize),
    Fixed(T),
}

impl<T> Origin<T> {
    fn new(
        input: &Input,
        headers: &[String],
        parse: impl FnOnce(&str) -> Result<T, String>,
    ) -> Result<Self, Error> {
        Ok(match input {
            Input::Column(name) => Origin::Column(find_column(headers, name)?),
            Input::Fixed(text) => Origin::Fixed(parse(text).map_err(Error::Import)?),
        })
    }
}

fn currency_code(text: &str) -> Result<String, String> {
    if text.is_empty() {
        return Err("the currency is blank".into());
    }
    if text.len() != 3 || !text.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!("\"{text}\" is not a currency code such as EUR"));
    }
    Ok(text.to_ascii_uppercase())
}

/// Reads a file through a profile into commands for `version`. Changes nothing by itself.
pub fn import(
    state: &State,
    file: &SourceFile,
    profile: &ImportProfile,
    version: &str,
    options: &ImportOptions,
    author: &str,
    at: &str,
) -> Result<Imported, Error> {
    if !state.versions.iter().any(|v| v.id == version) {
        return refuse(format!("there is no version \"{version}\""));
    }
    let content = Content::load(&file.bytes, &profile.format)?;
    let mut imported = match &profile.content {
        ImportContent::Ledger { .. } => {
            import_ledger(state, file, &content, profile, version, options, author, at)?
        }
        ImportContent::Metrics { .. } => {
            import_metrics(state, &content, profile, version, options)?
        }
    };
    if !state.model.import_profiles.contains(profile) {
        let profile = profile.clone();
        imported
            .commands
            .insert(0, Command::PutImportProfile { profile });
    }
    Ok(imported)
}

fn check_rejected(rejected: &[Reject], options: &ImportOptions) -> Result<(), Error> {
    if rejected.is_empty() || options.skip_unreadable {
        return Ok(());
    }
    Err(Error::Unreadable(rejected.to_vec()))
}

fn check_open(state: &State, version: &str, periods: &[Period]) -> Result<(), Error> {
    match periods.iter().find(|p| state.is_closed(version, **p)) {
        Some(period) => refuse(format!(
            "{version} {period} is closed; reopen it before importing"
        )),
        None => Ok(()),
    }
}

fn check_control_total(total: Decimal, options: &ImportOptions) -> Result<(), Error> {
    match options.control_total {
        Some(expected) if expected != total => refuse(format!(
            "the file adds up to {total}, not to the control total {expected}: the difference is {}",
            total - expected
        )),
        _ => Ok(()),
    }
}

/// The lines of one period while they are read.
#[derive(Default)]
struct Pending {
    rows: Vec<u32>,
    amounts: Vec<Decimal>,
    currencies: ColumnBuilder,
    dimensions: Vec<ColumnBuilder>,
}

#[allow(clippy::too_many_arguments)]
fn import_ledger(
    state: &State,
    file: &SourceFile,
    content: &Content,
    profile: &ImportProfile,
    version: &str,
    options: &ImportOptions,
    author: &str,
    at: &str,
) -> Result<Imported, Error> {
    let ImportContent::Ledger {
        amount,
        currency,
        period,
        dimensions,
    } = &profile.content
    else {
        unreachable!("called for ledgers");
    };
    let format = &profile.format;
    let header = content.header(format)?;
    let column = |name: &str| find_column(&header, name);
    for id in dimensions.keys() {
        if !state.model.dimensions.iter().any(|d| d.id == *id) {
            return refuse(format!("the model has no dimension \"{id}\""));
        }
    }
    let (amount, credit) = match amount {
        AmountColumns::Signed(name) => (column(name)?, None),
        AmountColumns::DebitCredit { debit, credit } => (column(debit)?, Some(column(credit)?)),
    };
    let currency = Origin::new(currency, &header, currency_code)?;
    let period = Origin::new(period, &header, |text| parse_period(text, format.dates))?;
    let columns = dimensions
        .values()
        .map(|name| column(name))
        .collect::<Result<Vec<_>, _>>()?;

    let read_amount = |row: &Row, currency: &str| -> Result<(Decimal, bool), String> {
        let read = |at: usize| {
            if let Cell::Text(text) = row.cell(at) {
                check_symbol(&text, currency)?;
            }
            row.cell(at).number(format.decimal_mark)
        };
        let debit = read(amount)?;
        let Some(credit) = credit else {
            return debit.ok_or("the amount is blank".into());
        };
        match (debit, read(credit)?) {
            (None, None) => Err("debit and credit are both blank".into()),
            (debit, credit) => {
                let (debit, credit) = (debit.unwrap_or_default(), credit.unwrap_or_default());
                let amount = debit.0 - credit.0;
                if amount.abs() > Decimal::MAX_INPUT {
                    return Err(format!("debit less credit is {amount}, which is too large"));
                }
                Ok((amount, debit.1 || credit.1))
            }
        }
    };

    let mut pending: BTreeMap<Period, Pending> = BTreeMap::new();
    let mut rejected: Vec<(Option<Period>, Reject)> = Vec::new();
    let mut totals: BTreeMap<String, Decimal> = BTreeMap::new();
    let mut rounded = 0;
    content.each_line(format, &header, |number, row, problem| {
        let when = match &period {
            Origin::Column(at) => row.cell(*at).period(format.dates),
            Origin::Fixed(period) => Ok(*period),
        };
        let read = || {
            if let Some(problem) = problem {
                return Err(problem);
            }
            let when = when.clone()?;
            let code = match &currency {
                Origin::Column(at) => currency_code(&row.cell(*at).text())?,
                Origin::Fixed(code) => code.clone(),
            };
            let (amount, rounded) = read_amount(&row, &code)?;
            Ok((when, amount, rounded, code))
        };
        match read() {
            Ok((when, amount, was_rounded, code)) => {
                let lines = pending.entry(when).or_default();
                lines.rows.push(number);
                lines.amounts.push(amount);
                lines.currencies.push(&code);
                lines
                    .dimensions
                    .resize_with(columns.len(), ColumnBuilder::default);
                for (values, at) in lines.dimensions.iter_mut().zip(&columns) {
                    values.push(&row.cell(*at).text());
                }
                *totals.entry(code).or_default() += amount;
                rounded += usize::from(was_rounded);
            }
            Err(reason) => rejected.push((
                when.ok(),
                Reject {
                    row: number,
                    reason,
                },
            )),
        }
        ControlFlow::Continue(())
    })?;

    let all_rejected: Vec<Reject> = rejected.iter().map(|(_, r)| r.clone()).collect();
    check_rejected(&all_rejected, options)?;
    let periods: Vec<Period> = pending.keys().copied().collect();
    let Some(first) = periods.first().copied() else {
        return refuse("the file has no rows that can be imported");
    };
    check_open(state, version, &periods)?;
    if options.control_total.is_some() && totals.len() > 1 {
        return refuse("a control total needs a file in a single currency");
    }
    check_control_total(totals.values().copied().sum(), options)?;

    let mut commands = Vec::new();
    for old in state.batches.iter().filter(|b| b.version == version) {
        if options.replace && old.source == profile.id && periods.contains(&old.period) {
            commands.push(Command::RemoveBatch { id: old.id.clone() });
        } else if old.sha256 == file.sha256 {
            return refuse(format!(
                "this file was already imported into {version} on {}, as \"{}\" for {}",
                old.imported_at, old.file_name, old.period
            ));
        }
    }
    let rows = pending.values().map(|p| p.rows.len()).sum();
    for (period, lines) in pending {
        let mine =
            |when: &Option<Period>| when.filter(|p| periods.contains(p)).unwrap_or(first) == period;
        let batch = Batch {
            id: format!(
                "{version}/{period}/{}/{}",
                profile.id,
                file.sha256.get(..12).unwrap_or(&file.sha256)
            ),
            source: profile.id.clone(),
            version: version.into(),
            period,
            file_name: file.file_name.clone(),
            sha256: file.sha256.clone(),
            imported_at: at.into(),
            author: author.into(),
            rejected: rejected
                .iter()
                .filter(|(when, _)| mine(when))
                .map(|(_, reject)| reject.clone())
                .collect(),
            lines: Lines {
                rows: lines.rows,
                amounts: lines.amounts,
                currencies: lines.currencies.finish(),
                dimensions: dimensions
                    .keys()
                    .cloned()
                    .zip(lines.dimensions.into_iter().map(ColumnBuilder::finish))
                    .collect(),
            },
        };
        commands.push(Command::AddBatch {
            batch: Arc::new(batch),
        });
    }
    Ok(Imported {
        commands,
        rows,
        rejected: all_rejected,
        periods,
        totals,
        rounded,
    })
}

/// What a name in a metrics file refers to.
enum Named<'a> {
    One(&'a str),
    Parent,
    Several,
}

/// Cost objects of all tiers by folded id, name and alias. An id wins over a name.
fn object_names(model: &Model) -> HashMap<String, Named<'_>> {
    let parents = model.parents();
    let mut names: HashMap<String, Named> = HashMap::new();
    let named = |o: &CostObject| parents.contains(o.id.as_str());
    let mut ids = BTreeSet::new();
    for o in model.objects.values() {
        ids.insert(fold(&o.id));
        let what = if named(o) {
            Named::Parent
        } else {
            Named::One(&o.id)
        };
        names.insert(fold(&o.id), what);
    }
    for o in model.objects.values() {
        for name in o.names().map(fold).filter(|n| !ids.contains(n)) {
            let what = match names.get(&name) {
                Some(Named::One(id)) if *id != o.id => Named::Several,
                Some(Named::Parent | Named::Several) => Named::Several,
                _ if named(o) => Named::Parent,
                _ => Named::One(&o.id),
            };
            names.insert(name, what);
        }
    }
    names
}

fn import_metrics(
    state: &State,
    content: &Content,
    profile: &ImportProfile,
    version: &str,
    options: &ImportOptions,
) -> Result<Imported, Error> {
    let ImportContent::Metrics {
        metric,
        period,
        object,
        to,
        value,
    } = &profile.content
    else {
        unreachable!("called for metrics");
    };
    let format = &profile.format;
    let header = content.header(format)?;
    let find_metric = |text: &str| -> Result<&Metric, String> {
        let same = |name: &str| fold(name) == fold(text);
        let metrics = &state.model.metrics;
        if let Some(metric) = metrics.iter().find(|m| same(&m.id)) {
            return Ok(metric);
        }
        let mut named = metrics.iter().filter(|m| same(&m.name));
        match (named.next(), named.next()) {
            (Some(metric), None) => Ok(metric),
            (None, _) => Err(format!("\"{text}\" is not a metric of the model")),
            _ => Err(format!("\"{text}\" names two metrics")),
        }
    };
    let metric = Origin::new(metric, &header, find_metric)?;
    let period = Origin::new(period, &header, |text| parse_period(text, format.dates))?;
    let object = find_column(&header, object)?;
    let to = match to {
        Some(name) => Some(find_column(&header, name)?),
        None => None,
    };
    let value = find_column(&header, value)?;
    let names = object_names(&state.model);
    let find_object = |text: &str| match names.get(&fold(text)) {
        Some(Named::One(id)) => Ok((*id).to_string()),
        Some(Named::Parent) => Err(format!(
            "\"{text}\" groups other cost objects; give the values of those"
        )),
        Some(Named::Several) => Err(format!("\"{text}\" names two cost objects; use the id")),
        None if text.is_empty() => Err("the cost object is blank".into()),
        None => Err(format!("\"{text}\" is not a cost object of the model")),
    };

    type Values = BTreeMap<(Id, Option<Id>), Option<Decimal>>;
    let mut tables: BTreeMap<(Id, Period), Values> = BTreeMap::new();
    let mut rejected = Vec::new();
    let mut totals: BTreeMap<String, Decimal> = BTreeMap::new();
    let (mut rows, mut rounded) = (0, 0);
    content.each_line(format, &header, |number, row, problem| {
        let read = || -> Result<(), String> {
            if let Some(problem) = problem {
                return Err(problem);
            }
            let metric = match &metric {
                Origin::Column(at) => find_metric(&row.cell(*at).text())?,
                Origin::Fixed(metric) => *metric,
            };
            let when = match &period {
                Origin::Column(at) => row.cell(*at).period(format.dates)?,
                Origin::Fixed(period) => *period,
            };
            let from = find_object(&row.cell(object).text())?;
            let to = to.map(|at| row.cell(at).text()).filter(|t| !t.is_empty());
            let to = match (metric.pair, to) {
                (true, Some(to)) => Some(find_object(&to)?),
                (false, None) => None,
                (true, None) => {
                    return Err(format!("\"{}\" needs a second cost object", metric.name));
                }
                (false, Some(_)) => {
                    return Err(format!("\"{}\" is about one cost object only", metric.name));
                }
            };
            let value = row.cell(value).number(format.decimal_mark)?;
            let table = tables.entry((metric.id.clone(), when)).or_default();
            if table.contains_key(&(from.clone(), to.clone())) {
                return Err(format!(
                    "a second value of \"{}\" for \"{from}\" in {when}",
                    metric.name
                ));
            }
            table.insert((from, to), value.map(|v| v.0));
            let (value, was_rounded) = value.unwrap_or_default();
            *totals.entry(metric.id.clone()).or_default() += value;
            rounded += usize::from(was_rounded);
            rows += 1;
            Ok(())
        };
        if let Err(reason) = read() {
            rejected.push(Reject {
                row: number,
                reason,
            });
        }
        ControlFlow::Continue(())
    })?;
    check_rejected(&rejected, options)?;
    if rows == 0 {
        return refuse("the file has no rows that can be imported");
    }
    let periods: BTreeSet<Period> = tables.keys().map(|(_, period)| *period).collect();
    let periods: Vec<Period> = periods.into_iter().collect();
    check_open(state, version, &periods)?;
    check_control_total(totals.values().copied().sum(), options)?;
    let commands = tables
        .into_iter()
        .map(|((metric, period), table)| Command::SetMetricValues {
            metric,
            version: version.into(),
            period,
            values: table
                .into_iter()
                .map(|((object, to), value)| MetricValue { object, to, value })
                .collect(),
            replace: options.replace,
        })
        .collect();
    Ok(Imported {
        commands,
        rows,
        rejected,
        periods,
        totals,
        rounded,
    })
}

// Cost objects and taxonomies.

/// Reads a file with known headers. `f` gets a function from header to text, blank when absent.
fn each_record(
    file: &SourceFile,
    needed: &[&str],
    known: &BTreeSet<&str>,
    mut f: impl FnMut(&dyn Fn(&str) -> Option<String>) -> Result<(), String>,
) -> Result<(), Error> {
    let format = detect_layout(file, &mut vec![])?;
    let content = Content::load(&file.bytes, &format)?;
    let header = content.header(&format)?;
    for name in needed {
        find_column(&header, name)?;
    }
    let mut columns = BTreeMap::new();
    for name in header.iter().filter(|n| !n.is_empty()) {
        let Some(known) = known.iter().find(|k| fold(k) == fold(name)) else {
            let known: Vec<String> = known.iter().map(|k| (*k).to_string()).collect();
            return refuse(format!(
                "the column \"{name}\" means nothing here; expected {}",
                quoted(&known)
            ));
        };
        columns.insert(*known, find_column(&header, name)?);
    }
    let mut rejected = Vec::new();
    content.each_line(&format, &header, |number, row, problem| {
        let get = |name: &str| {
            columns
                .get(name)
                .map(|at| row.cell(*at).text().into_owned())
        };
        if let Err(reason) = problem.map_or(Ok(()), Err).and_then(|()| f(&get)) {
            rejected.push(Reject {
                row: number,
                reason,
            });
        }
        ControlFlow::Continue(())
    })?;
    if rejected.is_empty() {
        Ok(())
    } else {
        Err(Error::Unreadable(rejected))
    }
}

/// An id or a name that a row must have.
fn required(get: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<String, String> {
    get(name)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("the {name} is blank"))
}

/// Reads cost objects from a file with the header
/// `id,name,tier,parent,pass_through,aliases` followed by dimension ids.
///
/// Aliases are separated by `|`. An object that exists keeps what the file has no column for.
pub fn import_objects(model: &Model, file: &SourceFile) -> Result<Vec<Command>, Error> {
    let mut known = BTreeSet::from(["id", "name", "tier", "parent", "pass_through", "aliases"]);
    known.extend(model.dimensions.iter().map(|d| d.id.as_str()));
    let mut seen = BTreeSet::new();
    let mut commands = Vec::new();
    each_record(file, &["id", "name", "tier"], &known, |get| {
        let id = required(get, "id")?;
        if !seen.insert(fold(&id)) {
            return Err(format!("a second row for \"{id}\""));
        }
        let tier = required(get, "tier")?;
        let same = |name: &str| fold(name) == fold(&tier);
        let tier = model
            .tiers
            .iter()
            .find(|t| same(&t.id))
            .or_else(|| model.tiers.iter().find(|t| same(&t.name)))
            .ok_or_else(|| format!("the model has no tier \"{tier}\""))?;
        let mut object = model.objects.get(&id).cloned().unwrap_or_default();
        object.name = required(get, "name")?;
        object.id = id;
        object.tier = tier.id.clone();
        if let Some(parent) = get("parent") {
            object.parent = Some(parent).filter(|p| !p.is_empty());
        }
        if let Some(text) = get("pass_through") {
            object.pass_through = match fold(&text).as_str() {
                "true" | "yes" | "1" => true,
                "false" | "no" | "0" | "" => false,
                _ => return Err(format!("pass_through is \"{text}\", not true or false")),
            };
        }
        if let Some(aliases) = get("aliases") {
            object.aliases = aliases
                .split('|')
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .map(Into::into)
                .collect();
        }
        for dimension in &model.dimensions {
            match get(&dimension.id) {
                Some(value) if value.is_empty() => {
                    object.dimensions.remove(&dimension.id);
                }
                Some(value) => {
                    object.dimensions.insert(dimension.id.clone(), value);
                }
                None => {}
            }
        }
        commands.push(Command::PutObject { object });
        Ok(())
    })?;
    Ok(commands)
}

/// Reads a taxonomy the user is entitled to use, from a file with the header `id,name,parent`.
pub fn import_taxonomy(
    file: &SourceFile,
    id: &str,
    name: &str,
    version: &str,
) -> Result<Command, Error> {
    let known = BTreeSet::from(["id", "name", "parent"]);
    let mut seen = BTreeSet::new();
    let mut categories = Vec::new();
    each_record(file, &["id", "name"], &known, |get| {
        let id = required(get, "id")?;
        if !seen.insert(id.clone()) {
            return Err(format!("a second row for \"{id}\""));
        }
        categories.push(Category {
            id,
            name: required(get, "name")?,
            parent: get("parent").filter(|p| !p.is_empty()),
        });
        Ok(())
    })?;
    Ok(Command::PutTaxonomy {
        taxonomy: Taxonomy {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            categories,
        },
    })
}
