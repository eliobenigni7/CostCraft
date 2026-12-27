//! Rows of a text file or a workbook, and the numbers and dates written in them.

use std::borrow::Cow;
use std::io::Cursor;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{
    Data, DataRef, DataType, Range, Reader, Sheets, Xls, XlsOptions, Xlsb, Xlsx, XlsxError,
};
use costcraft_core::{DateOrder, Decimal, DecimalMark, Encoding, Period, TextFormat};
use csv::StringRecord;

use crate::Error;

const MAX_CELL: usize = 32 << 10;
const MAX_COLUMNS: usize = 400;
const MAX_ROWS: usize = 5_000_000;
/// The rectangle around the used cells of a sheet, which is held in memory: about 1 GB.
const MAX_CELLS: usize = 40_000_000;
/// What the parts of a workbook may take once unpacked.
const MAX_WORKBOOK: u64 = 2 << 30;

const BOM: &[u8] = b"\xef\xbb\xbf";
const ZIP: &[u8] = b"PK\x03\x04";
const OLE: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

fn refuse<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error::Import(message.into()))
}

pub(crate) fn is_workbook(bytes: &[u8]) -> bool {
    bytes.starts_with(ZIP) || bytes.starts_with(OLE)
}

type Workbook<'a> = Sheets<Cursor<&'a [u8]>>;

/// Opens a workbook whose parts do not expand beyond the limit.
pub(crate) fn open_workbook(bytes: &[u8]) -> Result<Workbook<'_>, Error> {
    if bytes.starts_with(ZIP) {
        let expanded = || -> zip::result::ZipResult<u64> {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
            let mut total = 0u64;
            for at in 0..archive.len() {
                total = total.saturating_add(archive.by_index_raw(at)?.size());
            }
            Ok(total)
        };
        match expanded() {
            Ok(size) if size <= MAX_WORKBOOK => {}
            Ok(_) => return refuse("the workbook is too large once unpacked"),
            Err(e) => return Err(Error::Format(format!("the workbook is damaged: {e}"))),
        }
    }
    guarded(|| {
        let source = Cursor::new(bytes);
        if bytes.starts_with(OLE) {
            // This format is read whole when it is opened.
            let mut options = XlsOptions::default();
            options.max_cells = MAX_CELLS;
            return Xls::new_with_options(source, options)
                .map(Sheets::Xls)
                .map_err(|e| e.to_string());
        }
        if let Ok(book) = Xlsx::new(source.clone()) {
            return Ok(Sheets::Xlsx(book));
        }
        // An OpenDocument sheet could only be checked after reading it whole.
        Xlsb::new(source)
            .map(Sheets::Xlsb)
            .map_err(|_| "it is not an Excel workbook; save it as .xlsx or .csv".into())
    })
}

/// The used cells of a sheet. A few cells far apart would make a grid of billions, so their
/// extent is checked before the grid is built.
fn read_sheet(book: &mut Workbook, name: &str) -> Result<Range<Data>, Error> {
    if matches!(book, Sheets::Xls(_)) {
        return guarded(|| book.worksheet_range(name).map_err(|e| e.to_string()));
    }
    let mut cells = Vec::new();
    let (mut first, mut last) = ((u32::MAX, u32::MAX), (0, 0));
    let mut text = 0;
    let mut add = |cell: calamine::Cell<DataRef>| -> Result<(), String> {
        let (row, column) = cell.get_position();
        let value = Data::from(cell.get_value().clone());
        if value.is_empty() {
            return Ok(());
        }
        first = (row.min(first.0), column.min(first.1));
        last = (row.max(last.0), column.max(last.1));
        let rows = (last.0 - first.0) as usize + 1;
        let columns = (last.1 - first.1) as usize + 1;
        if columns > MAX_COLUMNS {
            return Err(format!(
                "its cells span {columns} columns, more than {MAX_COLUMNS}"
            ));
        }
        if rows > MAX_ROWS || rows * columns > MAX_CELLS || cells.len() == MAX_CELLS {
            return Err(format!(
                "its cells span {rows} rows and {columns} columns, which is too many"
            ));
        }
        // A text that many cells share is stored once in the file.
        text += value.get_string().map_or(0, str::len) as u64;
        if text > MAX_WORKBOOK {
            return Err("its texts are too large".into());
        }
        cells.push(calamine::Cell::new((row, column), value));
        Ok(())
    };
    guarded(|| {
        match book {
            Sheets::Xlsx(book) => match book.worksheet_cells_reader(name) {
                Ok(mut reader) => {
                    while let Some(cell) = reader.next_cell().map_err(|e| e.to_string())? {
                        add(cell)?;
                    }
                }
                // Only a chart.
                Err(XlsxError::NotAWorksheet(_)) => {}
                Err(e) => return Err(e.to_string()),
            },
            Sheets::Xlsb(book) => {
                let mut reader = book
                    .worksheet_cells_reader(name)
                    .map_err(|e| e.to_string())?;
                while let Some(cell) = reader.next_cell().map_err(|e| e.to_string())? {
                    add(cell)?;
                }
            }
            Sheets::Xls(_) | Sheets::Ods(_) => {}
        }
        Ok(())
    })?;
    guarded(|| Range::from_sparse(cells).map_err(|e| e.to_string()))
}

/// A damaged workbook must not take the application down, whatever the library does with it.
fn guarded<T>(read: impl FnOnce() -> Result<T, String>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(read))
        .unwrap_or_else(|_| Err("its contents make no sense".into()))
        .map_err(|e| Error::Format(format!("the workbook cannot be read: {e}")))
}

pub(crate) enum Content<'a> {
    Text(Cow<'a, str>),
    Sheet(Range<Data>),
}

impl<'a> Content<'a> {
    pub(crate) fn load(bytes: &'a [u8], format: &TextFormat) -> Result<Self, Error> {
        if is_workbook(bytes) {
            let mut book = open_workbook(bytes)?;
            let names = book.sheet_names();
            let name = match &format.sheet {
                Some(name) if names.contains(name) => name,
                Some(name) => {
                    return refuse(format!(
                        "the workbook has no sheet \"{name}\", only {}",
                        quoted(&names)
                    ));
                }
                None => match names.first() {
                    Some(name) => name,
                    None => return refuse("the workbook has no sheets"),
                },
            };
            return Ok(Self::Sheet(read_sheet(&mut book, name)?));
        }
        if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
            return refuse("the file is in UTF-16; save it again as CSV in UTF-8");
        }
        if bytes.contains(&0) {
            return refuse("this is neither a text file nor a workbook");
        }
        match format.encoding {
            Encoding::Utf8 => std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes))
                .map(|text| Self::Text(Cow::Borrowed(text)))
                .or_else(|e| {
                    let row = 1 + line_ends(bytes, 0..e.valid_up_to());
                    refuse(format!(
                        "row {row} is not valid UTF-8; the file may be in Windows-1252"
                    ))
                }),
            Encoding::Windows1252 => {
                let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
                Ok(Self::Text(text))
            }
        }
    }

    /// Calls `f` with every row that is not blank and its number, after `skip_rows`.
    pub(crate) fn each_row(
        &self,
        format: &TextFormat,
        mut f: impl FnMut(u32, Row) -> Result<ControlFlow<()>, Error>,
    ) -> Result<(), Error> {
        let mut count = 0;
        let mut give = |number: u32, row: Row| {
            if row.len() > MAX_COLUMNS {
                return refuse(format!("row {number} has more than {MAX_COLUMNS} columns"));
            }
            if (0..row.len()).any(|at| row.size(at) > MAX_CELL) {
                return refuse(format!("row {number} has a cell over 32 KiB"));
            }
            if (0..row.len()).all(|at| row.is_blank(at)) {
                return Ok(ControlFlow::Continue(()));
            }
            count += 1;
            // The header is a row too.
            if count > MAX_ROWS + 1 {
                return refuse("the file has more than 5 million rows");
            }
            f(number, row)
        };
        match self {
            Self::Sheet(range) => {
                let first = range.start().map_or(0, |(row, _)| row);
                for (number, row) in (first + 1..).zip(range.rows()) {
                    if number as usize > format.skip_rows
                        && give(number, Row::Sheet(row))?.is_break()
                    {
                        break;
                    }
                }
            }
            Self::Text(text) => {
                let delimiter = match u8::try_from(format.delimiter) {
                    Ok(d) if d.is_ascii() && !matches!(d, b'"' | b'\n' | b'\r') => d,
                    _ => return refuse("columns can only be separated by an ASCII character"),
                };
                let body = below(text, format.skip_rows).as_bytes();
                let mut reader = csv::ReaderBuilder::new()
                    .has_headers(false)
                    .flexible(true)
                    .delimiter(delimiter)
                    .buffer_capacity(1 << 16)
                    .from_reader(body);
                let mut record = StringRecord::new();
                let skipped = u32::try_from(format.skip_rows).unwrap_or(u32::MAX);
                let mut line = skipped.saturating_add(1);
                let mut at = 0;
                while reader
                    .read_record(&mut record)
                    .map_err(|e| Error::Import(format!("the file cannot be read: {e}")))?
                {
                    // The reader counts the blank lines above a record as part of it.
                    let blank = body[at..]
                        .iter()
                        .take_while(|b| matches!(b, b'\n' | b'\r'))
                        .count();
                    line += line_ends(body, at..at + blank);
                    at += blank;
                    let end = reader.position().byte() as usize;
                    let raw = &body[at..end];
                    if raw.contains(&b'"') && !quotes_close(raw, delimiter) {
                        return refuse(format!(
                            "row {line} has a quotation mark that is not closed, so the rows \
                             below it cannot be told apart"
                        ));
                    }
                    if give(line, Row::Text(&record))?.is_break() {
                        break;
                    }
                    line += line_ends(body, at..end);
                    at = end;
                }
            }
        }
        Ok(())
    }

    /// The first row that is not blank.
    pub(crate) fn header(&self, format: &TextFormat) -> Result<Vec<String>, Error> {
        let mut found = None;
        self.each_row(format, |_, row| {
            found = Some(row.texts());
            Ok(ControlFlow::Break(()))
        })?;
        found.ok_or_else(|| Error::Import("the file is empty".into()))
    }

    /// How many cells a row may have: as many as the header, or more when every row below it ends
    /// with the same number of blank cells, because a separator closes each line.
    pub(crate) fn width(&self, format: &TextFormat, header: &[String]) -> Result<usize, Error> {
        let mut is_header = true;
        let mut width = None;
        self.each_row(format, |_, row| {
            if std::mem::take(&mut is_header) {
                return Ok(ControlFlow::Continue(()));
            }
            let blank = (header.len()..row.len()).all(|at| row.is_blank(at));
            if row.len() > header.len() && blank && width.is_none_or(|w| w == row.len()) {
                width = Some(row.len());
                Ok(ControlFlow::Continue(()))
            } else {
                width = None;
                Ok(ControlFlow::Break(()))
            }
        })?;
        Ok(width.unwrap_or(header.len()))
    }

    /// Calls `f` with every row below the header; it gets why a row cannot be read.
    pub(crate) fn each_line(
        &self,
        format: &TextFormat,
        header: &[String],
        mut f: impl FnMut(u32, Row, Option<String>) -> ControlFlow<()>,
    ) -> Result<(), Error> {
        let width = self.width(format, header)?;
        let mut is_header = true;
        self.each_row(format, |number, row| {
            if std::mem::take(&mut is_header) {
                return Ok(ControlFlow::Continue(()));
            }
            // A separator inside a value shifts every column after it.
            let problem = (row.len() > width).then(|| {
                format!(
                    "it has {} columns and the header has {}",
                    row.len(),
                    header.len()
                )
            });
            Ok(f(number, row, problem))
        })
    }
}

/// How many lines end within `range`: at `\n`, `\r\n` or a lone `\r`, as the CSV reader has it.
fn line_ends(text: &[u8], range: std::ops::Range<usize>) -> u32 {
    let ends = |at: usize| match text[at] {
        b'\r' => true,
        b'\n' => at == 0 || text[at - 1] != b'\r',
        _ => false,
    };
    range.filter(|at| ends(*at)).count() as u32
}

fn below(text: &str, lines: usize) -> &str {
    let mut rest = text;
    for _ in 0..lines {
        let Some(at) = rest.find(['\r', '\n']) else {
            return "";
        };
        let end = if rest[at..].starts_with("\r\n") { 2 } else { 1 };
        rest = &rest[at + end..];
    }
    rest
}

/// Whether every quoted value of a record ends before a separator. The CSV reader accepts others
/// and silently takes the following rows into one cell.
fn quotes_close(raw: &[u8], delimiter: u8) -> bool {
    let mut at = 0;
    loop {
        if raw.get(at) == Some(&b'"') {
            at += 1;
            loop {
                match raw[at..].iter().position(|b| *b == b'"') {
                    None => return false,
                    Some(next) => at += next + 1,
                }
                if raw.get(at) != Some(&b'"') {
                    break;
                }
                at += 1;
            }
            if !matches!(raw.get(at), None | Some(b'\r' | b'\n')) && raw.get(at) != Some(&delimiter)
            {
                return false;
            }
        }
        match raw[at..].iter().position(|b| *b == delimiter) {
            Some(next) => at += next + 1,
            None => return true,
        }
    }
}

pub(crate) fn quoted(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
    names.join(", ")
}

pub(crate) enum Row<'a> {
    Text(&'a StringRecord),
    Sheet(&'a [Data]),
}

pub(crate) enum Cell<'a> {
    Text(Cow<'a, str>),
    /// A number of a workbook, which stores 64-bit floating point.
    Number(f64),
    Date(u16, u8, u8),
}

impl<'a> Row<'a> {
    pub(crate) fn len(&self) -> usize {
        match self {
            Row::Text(record) => record.len(),
            Row::Sheet(cells) => cells.len(),
        }
    }

    fn size(&self, at: usize) -> usize {
        match self {
            Row::Text(record) => record[at].len(),
            Row::Sheet(cells) => cells[at].get_string().map_or(0, str::len),
        }
    }

    pub(crate) fn is_blank(&self, at: usize) -> bool {
        match self {
            Row::Text(record) => record.get(at).is_none_or(|t| t.trim().is_empty()),
            Row::Sheet(cells) => match cells.get(at) {
                None | Some(Data::Empty) => true,
                Some(Data::String(t)) => t.trim().is_empty(),
                Some(_) => false,
            },
        }
    }

    /// The trimmed cell; blank beyond the end of the row.
    pub(crate) fn cell(&self, at: usize) -> Cell<'a> {
        let text = |t: &'a str| Cell::Text(Cow::Borrowed(t.trim()));
        match self {
            Row::Text(record) => text(record.get(at).unwrap_or("")),
            Row::Sheet(cells) => match cells.get(at) {
                None | Some(Data::Empty) => text(""),
                Some(Data::String(t) | Data::DateTimeIso(t) | Data::DurationIso(t)) => text(t),
                Some(Data::Int(i)) => Cell::Number(*i as f64),
                Some(Data::Float(f)) => Cell::Number(*f),
                Some(Data::Bool(b)) => text(if *b { "true" } else { "false" }),
                Some(Data::DateTime(d)) if d.is_datetime() => {
                    let (year, month, day, ..) = d.to_ymd_hms_milli();
                    Cell::Date(year, month, day)
                }
                Some(Data::DateTime(d)) => Cell::Number(d.as_f64()),
                Some(Data::Error(e)) => Cell::Text(Cow::Owned(e.to_string())),
            },
        }
    }

    pub(crate) fn texts(&self) -> Vec<String> {
        (0..self.len())
            .map(|at| self.cell(at).text().into_owned())
            .collect()
    }
}

impl<'a> Cell<'a> {
    pub(crate) fn text(self) -> Cow<'a, str> {
        match self {
            Cell::Text(text) => text,
            // The shortest text that reads back as the same floating point number: what the user
            // typed, unless the workbook calculated it.
            Cell::Number(number) => Cow::Owned(number.to_string()),
            Cell::Date(y, m, d) => Cow::Owned(format!("{y:04}-{m:02}-{d:02}")),
        }
    }

    /// `None` when blank. The flag is true when digits past the twelfth decimal were rounded.
    pub(crate) fn number(self, mark: DecimalMark) -> Result<Option<(Decimal, bool)>, String> {
        match self {
            Cell::Text(text) if text.is_empty() => Ok(None),
            Cell::Text(text) => parse_number(&text, mark).map(Some),
            Cell::Number(_) => Decimal::parse(&self.text()).map(Some),
            Cell::Date(..) => Err(format!("\"{}\" is a date, not a number", self.text())),
        }
    }

    pub(crate) fn period(self, order: DateOrder) -> Result<Period, String> {
        match self {
            Cell::Date(year, month, _) if let Some(period) = Period::new(year, month) => Ok(period),
            // 2026.10 and 2026.1 are the same number.
            Cell::Number(number) if number.fract() != 0.0 => Err(format!(
                "{number} is a number with decimals, and October would read as January; store \
                 periods as text, such as 2026-10, or as dates"
            )),
            _ => parse_period(&self.text(), order),
        }
    }
}

/// Why the currency symbol of an amount cannot be right for the currency of its line.
pub(crate) fn check_symbol(amount: &str, currency: &str) -> Result<(), String> {
    const DOLLARS: &str = "USD AUD BBD BMD BND BSD BZD CAD CLP COP CVE DOP FJD GYD HKD JMD KYD LRD \
                           MXN NAD NZD SBD SGD SRD TTD TWD UYU XCD ARS";
    let fits = match amount.chars().find(|c| matches!(c, '€' | '$' | '£')) {
        Some('€') => currency == "EUR",
        Some('£') => currency == "GBP",
        Some(_) => DOLLARS.split(' ').any(|code| code == currency),
        None => true,
    };
    if fits {
        Ok(())
    } else {
        Err(format!(
            "the amount is \"{amount}\" and the currency {currency}"
        ))
    }
}

/// Reads `1.234,50`, `(12.00)`, `€ 1 000-` and the like. Groups must have three digits.
pub(crate) fn parse_number(text: &str, mark: DecimalMark) -> Result<(Decimal, bool), String> {
    let fail = || format!("\"{text}\" is not a number");
    let mut body = text.trim();
    let mut negative = false;
    if let Some(inside) = body.strip_prefix('(').and_then(|b| b.strip_suffix(')')) {
        (negative, body) = (true, inside.trim());
    }
    let (mut signed, mut symbol) = (negative, false);
    loop {
        let minus = |c| matches!(c, '-' | '\u{2212}');
        let currency = |c| matches!(c, '€' | '$' | '£');
        let (seen, rest) = if let Some(rest) = body.strip_prefix(minus) {
            negative = true;
            (&mut signed, rest)
        } else if let Some(rest) = body.strip_suffix(minus) {
            negative = true;
            (&mut signed, rest)
        } else if let Some(rest) = body.strip_prefix('+') {
            (&mut signed, rest)
        } else if let Some(rest) = body.strip_prefix(currency) {
            (&mut symbol, rest)
        } else if let Some(rest) = body.strip_suffix(currency) {
            (&mut symbol, rest)
        } else {
            break;
        };
        // One sign and one symbol at most.
        if std::mem::replace(seen, true) {
            return Err(fail());
        }
        body = rest.trim();
    }

    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => body.split_at(at),
        None => (body, ""),
    };
    let (point, group) = match mark {
        DecimalMark::Point => ('.', ','),
        DecimalMark::Comma => (',', '.'),
    };
    let (whole, fraction) = mantissa.split_once(point).unwrap_or((mantissa, ""));
    let mut plain = String::with_capacity(body.len() + 1);
    if negative {
        plain.push('-');
    }
    let separator = |c: char| c == group || matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\'' | '’');
    match whole.chars().find(|c| separator(*c)) {
        None => plain.push_str(whole),
        Some(separator) => {
            for (at, digits) in whole.split(separator).enumerate() {
                let fits = match at {
                    0 => matches!(digits.len(), 1..=3) && !digits.starts_with('0'),
                    _ => digits.len() == 3,
                };
                if !fits {
                    return Err(fail());
                }
                plain.push_str(digits);
            }
        }
    }
    plain.push('.');
    plain.push_str(fraction);
    plain.push_str(exponent);
    // Refuses anything that is not a digit in what is left, and values out of range.
    Decimal::parse(&plain).map_err(|e| if e.ends_with("large") { e } else { fail() })
}

/// The month of a date or period. Forms that start with a four-digit year, and `03/2026`, read
/// the same in every order.
pub(crate) fn parse_period(text: &str, order: DateOrder) -> Result<Period, String> {
    let text = text.trim();
    if text.len() == 6 && text.ends_with(".1") {
        return Err(format!(
            "\"{text}\" can be January, or October without its zero; write 2026-01 or 2026-10"
        ));
    }
    let read = || -> Option<Period> {
        // Leaves out a time of day.
        let date = text.split([' ', 'T']).next()?;
        let parts: Vec<&str> = date.split(['-', '/', '.']).collect();
        if !parts
            .iter()
            .all(|p| matches!(p.len(), 1..=8) && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let two = |p: &str| (p.len() <= 2).then(|| p.parse::<u32>().ok()).flatten();
        let four = |p: &str| (p.len() == 4).then(|| p.parse::<u32>().ok()).flatten();
        let on = |y: u32, m: u32, d: u32| {
            chrono::NaiveDate::from_ymd_opt(y as i32, m, d)?;
            Period::new(y as u16, m as u8)
        };
        match parts[..] {
            [p] if p.len() == 6 => on(four(&p[..4])?, two(&p[4..])?, 1),
            [p] if p.len() == 8 => {
                let year_first = || on(four(&p[..4])?, two(&p[4..6])?, two(&p[6..])?);
                year_first().or_else(|| {
                    let (a, b, y) = (two(&p[..2])?, two(&p[2..4])?, four(&p[4..])?);
                    match order {
                        DateOrder::YearFirst => None,
                        DateOrder::DayFirst => on(y, b, a),
                        DateOrder::MonthFirst => on(y, a, b),
                    }
                })
            }
            [a, b] => match (four(a), four(b)) {
                (Some(year), _) => on(year, two(b)?, 1),
                (_, Some(year)) => on(year, two(a)?, 1),
                _ => None,
            },
            [y, m, d] if y.len() == 4 => on(four(y)?, two(m)?, two(d)?),
            [a, b, y] => {
                let year = match y.len() {
                    // `26-03-31` could start with the year.
                    2 if !date.contains('-') => 2000 + two(y)?,
                    _ => four(y)?,
                };
                match order {
                    DateOrder::YearFirst => None,
                    DateOrder::DayFirst => on(year, two(b)?, two(a)?),
                    DateOrder::MonthFirst => on(year, two(a)?, two(b)?),
                }
            }
            _ => None,
        }
    };
    read().ok_or_else(|| format!("\"{text}\" is not a date or period"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_the_decimal_mark() {
        use DecimalMark::{Comma, Point};
        let nbsp = "1\u{a0}234,5";
        let narrow = "1\u{202f}234\u{202f}567";
        for (text, mark, expected) in [
            ("1,234.50", Point, "1234.5"),
            ("1.234,50", Comma, "1234.5"),
            ("1.234", Point, "1.234"),
            ("1.234", Comma, "1234"),
            (nbsp, Comma, "1234.5"),
            (narrow, Point, "1234567"),
            ("1'234.5", Point, "1234.5"),
            ("12-", Point, "-12"),
            ("-12", Point, "-12"),
            ("\u{2212}12", Point, "-12"),
            ("+12", Point, "12"),
            ("(1,000.10)", Point, "-1000.1"),
            ("€ 12,5", Comma, "12.5"),
            ("-€12", Point, "-12"),
            ("(£ 3)", Point, "-3"),
            ("12.50 $", Point, "12.5"),
            (",5", Comma, "0.5"),
            ("1,5E+03", Comma, "1500"),
        ] {
            let (value, rounded) = parse_number(text, mark).unwrap();
            assert_eq!(
                (value.to_string().as_str(), rounded),
                (expected, false),
                "{text}"
            );
        }
        for (text, mark) in [
            ("1,23", Point),
            ("1.23", Comma),
            ("0,123", Point),
            ("1,2345", Point),
            ("1,234,56", Point),
            ("1 234,567", Point),
            ("1.234.5", Comma),
            ("1234,567", Point),
            ("--1", Point),
            ("-1-", Point),
            ("(-1)", Point),
            ("€", Point),
            ("", Point),
            ("-", Point),
            (".", Point),
            ("EUR 5", Point),
            ("12%", Point),
            ("1e99", Point),
            ("٣", Point),
        ] {
            assert!(parse_number(text, mark).is_err(), "{text}");
        }
        assert!(parse_number("0.1234567890123", Point).unwrap().1);
    }

    #[test]
    fn dates_follow_their_order() {
        use DateOrder::*;
        for (text, order, expected) in [
            ("2026-03-31", DayFirst, "2026-03"),
            ("2026-03", MonthFirst, "2026-03"),
            ("202603", YearFirst, "2026-03"),
            ("20260331", DayFirst, "2026-03"),
            ("31032026", DayFirst, "2026-03"),
            ("03/2026", YearFirst, "2026-03"),
            ("03/04/2026", DayFirst, "2026-04"),
            ("03/04/2026", MonthFirst, "2026-03"),
            ("3.4.26", DayFirst, "2026-04"),
            ("31/03/2026 14:05", DayFirst, "2026-03"),
            ("2026-03-31T14:05:09Z", YearFirst, "2026-03"),
        ] {
            assert_eq!(
                parse_period(text, order).unwrap().to_string(),
                expected,
                "{text}"
            );
        }
        for (text, order) in [
            ("03/04/2026", YearFirst),
            ("31/03/2026", MonthFirst),
            ("30/02/2026", DayFirst),
            ("26-03-31", DayFirst),
            ("2026", YearFirst),
            ("2026-13", YearFirst),
            ("", YearFirst),
            ("éé/03/2026", DayFirst),
        ] {
            assert!(parse_period(text, order).is_err(), "{text}");
        }
    }

    #[test]
    fn quotes_must_close() {
        assert!(quotes_close(b"a,\"b \"\"c\"\", d\",e\r\n", b','));
        assert!(quotes_close(b"24\" monitor,5\n", b','));
        assert!(!quotes_close(b"\"24 monitor,5\nx,6\n", b','));
        assert!(!quotes_close(b"\"24 in\nx,\"27 in,6\n", b','));
    }
}
