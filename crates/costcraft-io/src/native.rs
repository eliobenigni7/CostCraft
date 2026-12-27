//! The `.costcraft` package (ADR 0008).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use costcraft_core::*;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::Error;
use crate::disk::{commit, file_error, stage};

const FORMAT: &str = "costcraft";
/// Version 2 added saved reports, which a program for version 1 would lose on saving.
const FORMAT_VERSION: u32 = 2;
const MANIFEST: &str = "manifest.json";
const LEDGER_HEADER: [&str; 3] = ["row", "amount", "currency"];
const METRICS_HEADER: [&str; 6] = ["metric", "version", "period", "object", "to", "value"];

const MAX_ENTRIES: usize = 10_000;
const MAX_JSON: u64 = 256 << 20;
/// Five years of 6 million lines take about 3 GiB as text; budgets and forecasts come on top.
const MAX_EXPANDED: u128 = 32 << 30;
/// Real ledgers deflate 5 to 40 times. Below the allowance the ratio does not matter.
const MAX_RATIO: u128 = 300;
const RATIO_ALLOWANCE: u128 = 64 << 20;
const ZIP64_FROM: usize = u32::MAX as usize;

/// Identifies the exact file that was read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub(crate) sha256_of_manifest: String,
}

#[derive(Debug)]
pub struct Opened {
    pub document: Document,
    pub stamp: Stamp,
}

/// Read before the rest, so that a newer format is refused as such and not as damage.
#[derive(Deserialize)]
struct Header {
    format: String,
    format_version: u32,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    format_version: u32,
    app_version: String,
    revision: u64,
    /// Hash over the names and hashes in `parts`.
    content: String,
    /// SHA-256 of every other entry.
    parts: BTreeMap<String, String>,
    batches: Vec<BatchPart>,
}

#[derive(Serialize, Deserialize)]
struct BatchPart {
    part: String,
    lines: usize,
    batch: Arc<Batch>,
}

/// The state without its model, ledger lines and metric values.
#[derive(Serialize, Deserialize)]
struct StateFile {
    versions: Vec<Version>,
    rates: Vec<(RateKey, Decimal)>,
    /// The models of closed periods, each stored once.
    closed_models: Vec<Arc<Model>>,
    closings: Vec<ClosingRow>,
    scenarios: Vec<Scenario>,
    #[serde(default)]
    reports: Vec<Report>,
}

#[derive(Serialize, Deserialize)]
struct ClosingRow {
    version: Id,
    period: Period,
    /// Position in `closed_models`.
    model: usize,
    author: String,
    at: String,
}

struct Package {
    archive: ZipArchive<BufReader<File>>,
    manifest: Manifest,
    stamp: Stamp,
}

pub fn open(path: &Path) -> Result<Opened, Error> {
    let Package {
        mut archive,
        manifest,
        stamp,
    } = open_package(path)?;
    let model: Arc<Model> = read_json(&mut archive, &manifest, "model.json")?;
    let rest: StateFile = read_json(&mut archive, &manifest, "state.json")?;
    let journal: Vec<JournalEntry> = read_json(&mut archive, &manifest, "journal.json")?;
    let metrics = read_part(&mut archive, &manifest, "metrics.csv", |r| read_metrics(r))?;
    let batches = read_batches(path, &manifest)?;

    let mut closings = BTreeMap::new();
    for row in rest.closings {
        let model = rest.closed_models.get(row.model).ok_or_else(|| {
            Error::Format("state.json refers to a closed model that is missing".into())
        })?;
        let closing = Closing {
            model: model.clone(),
            author: row.author,
            at: row.at,
        };
        closings.insert((row.version, row.period), closing);
    }
    let state = State {
        model,
        versions: rest.versions,
        batches,
        metrics,
        rates: rest.rates.into_iter().collect(),
        closings,
        scenarios: rest.scenarios,
        reports: rest.reports,
    };
    let document = Document::restore(state, journal, manifest.revision)
        .map_err(|e| Error::Format(format!("the file does not hold a valid model:\n{e}")))?;
    Ok(Opened { document, stamp })
}

/// Writes the whole package beside the target and renames it into place.
///
/// `expected` is the stamp of the file this document came from; with it, the save is refused
/// when the file on disk is another one. Pass `None` for "save as", which overwrites.
pub fn save(document: &Document, path: &Path, expected: Option<&Stamp>) -> Result<Stamp, Error> {
    let old = current(path, expected)?;
    let (temp, stamp) = stage(path, |out| write_package(document, old, out))?;
    // Never replace a good file with one that `open` would refuse.
    open_archive(temp.path())?;
    current(path, expected)?;
    commit(temp, path)?;
    Ok(stamp)
}

/// The package now at `path`, if there is a readable one, refused when it is not the expected one.
fn current(path: &Path, expected: Option<&Stamp>) -> Result<Option<Package>, Error> {
    match open_package(path) {
        Ok(package) if expected.is_none_or(|e| *e == package.stamp) => Ok(Some(package)),
        Err(Error::File { source, .. }) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) if expected.is_none() => Ok(None),
        _ => Err(Error::ChangedOnDisk(path.into())),
    }
}

fn damaged(part: &str, why: impl std::fmt::Display) -> Error {
    Error::Format(format!("the file is damaged: {part}: {why}"))
}

fn open_archive(path: &Path) -> Result<ZipArchive<BufReader<File>>, Error> {
    let file = File::open(path).map_err(file_error(path))?;
    let size = file.metadata().map_err(file_error(path))?.len();
    let archive = ZipArchive::new(BufReader::new(file)).map_err(|e| {
        Error::Format(format!(
            "{} is damaged or not a CostCraft file: {e}",
            path.display()
        ))
    })?;
    let expanded = archive.decompressed_size().unwrap_or(u128::MAX);
    let limit = MAX_EXPANDED.min(RATIO_ALLOWANCE + MAX_RATIO * u128::from(size));
    if archive.len() > MAX_ENTRIES || archive.has_duplicate_names() || expanded > limit {
        return Err(Error::Format(format!(
            "{} is refused: its contents expand beyond what a CostCraft file can hold",
            path.display()
        )));
    }
    Ok(archive)
}

fn open_package(path: &Path) -> Result<Package, Error> {
    let mut archive = open_archive(path)?;
    let bytes = read_entry(&mut archive, MANIFEST, MAX_JSON, |r| {
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    })?;
    let (bytes, sha256_of_manifest) = bytes;
    let header: Header = parse_json(&bytes, MANIFEST)?;
    if header.format != FORMAT {
        return Err(Error::Format(format!(
            "{} is not a CostCraft file",
            path.display()
        )));
    }
    if !(1..=FORMAT_VERSION).contains(&header.format_version) {
        return Err(Error::Format(format!(
            "{} has format version {}, and this CostCraft reads up to version {FORMAT_VERSION}. \
             Open it with a newer CostCraft",
            path.display(),
            header.format_version
        )));
    }
    let manifest: Manifest = parse_json(&bytes, MANIFEST)?;
    if manifest.content != content_hash(&manifest.parts) {
        return Err(damaged(MANIFEST, "its hash does not match"));
    }
    // One large part named thousands of times would be read as many times.
    let mut parts = BTreeSet::new();
    if let Some(twice) = manifest.batches.iter().find(|b| !parts.insert(&b.part)) {
        return Err(damaged(
            MANIFEST,
            format!("two imports share {}", twice.part),
        ));
    }
    Ok(Package {
        archive,
        manifest,
        stamp: Stamp { sha256_of_manifest },
    })
}

fn content_hash(parts: &BTreeMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    for (name, sha256) in parts {
        hasher.update(format!("{sha256}  {name}\n"));
    }
    hex(hasher)
}

pub(crate) fn hex(hasher: Sha256) -> String {
    format!("{:x}", hasher.finalize())
}

/// Hashes what passes through.
struct Hashing<T> {
    inner: T,
    hasher: Sha256,
}

impl<T> Hashing<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }
}

impl<T: Read> Read for Hashing<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

impl<T: Write> Write for Hashing<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Reads one entry to its end, which also checks its CRC, and returns its hash.
fn read_entry<T>(
    archive: &mut ZipArchive<BufReader<File>>,
    name: &str,
    limit: u64,
    parse: impl FnOnce(&mut dyn Read) -> Result<T, String>,
) -> Result<(T, String), Error> {
    let entry = archive.by_name(name).map_err(|e| match e {
        ZipError::FileNotFound => damaged(name, "it is missing"),
        e => damaged(name, e),
    })?;
    let size = entry.size();
    if size > limit {
        return Err(damaged(name, "it is larger than allowed"));
    }
    // One more than declared, because the CRC is checked by the read that meets the end.
    let mut reader = Hashing::new(entry.take(size.saturating_add(1)));
    let value = parse(&mut reader).map_err(|e| damaged(name, e))?;
    io::copy(&mut reader, &mut io::sink()).map_err(|e| damaged(name, e))?;
    Ok((value, hex(reader.hasher)))
}

fn read_part<T>(
    archive: &mut ZipArchive<BufReader<File>>,
    manifest: &Manifest,
    name: &str,
    parse: impl FnOnce(&mut dyn Read) -> Result<T, String>,
) -> Result<T, Error> {
    let limit = if name.ends_with(".json") {
        MAX_JSON
    } else {
        u64::MAX
    };
    let (value, sha256) = read_entry(archive, name, limit, parse)?;
    if manifest.parts.get(name) != Some(&sha256) {
        return Err(damaged(name, "its hash does not match"));
    }
    Ok(value)
}

fn parse_json<T: DeserializeOwned>(bytes: &[u8], name: &str) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|e| damaged(name, e))
}

fn read_json<T: DeserializeOwned>(
    archive: &mut ZipArchive<BufReader<File>>,
    manifest: &Manifest,
    name: &str,
) -> Result<T, Error> {
    read_part(archive, manifest, name, |r| {
        let mut bytes = Vec::new();
        r.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    })
}

/// Reads all ledger parts, several at a time.
fn read_batches(path: &Path, manifest: &Manifest) -> Result<Vec<Arc<Batch>>, Error> {
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, Arc<Batch>)>, Error> {
        let mut archive = open_archive(path)?;
        let mut done = Vec::new();
        while let at = next.fetch_add(1, Ordering::Relaxed)
            && let Some(item) = manifest.batches.get(at)
        {
            let lines = read_part(&mut archive, manifest, &item.part, |r| read_lines(r))?;
            if lines.len() != item.lines {
                return Err(damaged(&item.part, "lines are missing"));
            }
            // The manifest's copy has no lines, so this clones only the description.
            let mut batch = Batch::clone(&item.batch);
            batch.lines = lines;
            let batch = Arc::new(batch);
            remember_hash(&batch, manifest.parts[&item.part].clone());
            done.push((at, batch));
        }
        Ok(done)
    };
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(manifest.batches.len());
    let mut all = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        let mut all = Vec::new();
        for handle in handles {
            all.extend(
                handle
                    .join()
                    .map_err(|_| damaged("ledger", "it cannot be read"))??,
            );
        }
        Ok::<_, Error>(all)
    })?;
    all.sort_by_key(|(at, _)| *at);
    Ok(all.into_iter().map(|(_, batch)| batch).collect())
}

fn csv_reader(source: &mut dyn Read) -> csv::Reader<&mut dyn Read> {
    csv::ReaderBuilder::new()
        .buffer_capacity(1 << 16)
        .from_reader(source)
}

fn read_lines(source: &mut dyn Read) -> Result<Lines, String> {
    let mut reader = csv_reader(source);
    let header = reader.headers().map_err(|e| e.to_string())?.clone();
    let ids: Vec<&str> = header.iter().skip(LEDGER_HEADER.len()).collect();
    if !header.iter().take(LEDGER_HEADER.len()).eq(LEDGER_HEADER) {
        return Err("it has unexpected columns".into());
    }
    let mut lines = Lines::default();
    let mut currencies = ColumnBuilder::default();
    let mut columns: Vec<ColumnBuilder> = ids.iter().map(|_| ColumnBuilder::default()).collect();
    let mut record = csv::StringRecord::new();
    while reader.read_record(&mut record).map_err(|e| e.to_string())? {
        lines.rows.push(
            record[0]
                .parse()
                .map_err(|_| "a row number is unreadable")?,
        );
        lines.amounts.push(record[1].parse()?);
        currencies.push(&record[2]);
        for (column, value) in columns.iter_mut().zip(record.iter().skip(3)) {
            column.push(value);
        }
    }
    lines.currencies = currencies.finish();
    for (id, column) in ids.iter().zip(columns) {
        if lines
            .dimensions
            .insert((*id).into(), column.finish())
            .is_some()
        {
            return Err(format!("it has two columns \"{id}\""));
        }
    }
    Ok(lines)
}

fn read_metrics(source: &mut dyn Read) -> Result<BTreeMap<MetricKey, Arc<MetricTable>>, String> {
    let mut reader = csv_reader(source);
    if !reader
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .eq(METRICS_HEADER)
    {
        return Err("it has unexpected columns".into());
    }
    let mut metrics: BTreeMap<MetricKey, MetricTable> = BTreeMap::new();
    for record in reader.records() {
        let record = record.map_err(|e| e.to_string())?;
        let key = MetricKey {
            metric: record[0].into(),
            version: record[1].into(),
            period: record[2].parse()?,
        };
        let to = Some(record[4].to_string()).filter(|t| !t.is_empty());
        let value = record[5].parse()?;
        let table = metrics.entry(key).or_default();
        if table.insert((record[3].into(), to), value).is_some() {
            return Err(format!("two values for \"{}\"", &record[3]));
        }
    }
    Ok(metrics.into_iter().map(|(k, t)| (k, Arc::new(t))).collect())
}

/// Hashes of ledger parts read or written by this process. A batch behind an `Arc` that also has
/// a `Weak` cannot change, and its address is not reused, so the address identifies the content.
static HASHES: LazyLock<Mutex<Hashes>> = LazyLock::new(Mutex::default);
type Hashes = HashMap<usize, (Weak<Batch>, String)>;

fn remember_hash(batch: &Arc<Batch>, sha256: String) {
    let mut hashes = HASHES.lock().unwrap_or_else(|e| e.into_inner());
    hashes.retain(|_, (weak, _)| weak.strong_count() > 0);
    let key = Arc::as_ptr(batch) as usize;
    hashes.insert(key, (Arc::downgrade(batch), sha256));
}

fn known_hash(batch: &Arc<Batch>) -> Option<String> {
    let hashes = HASHES.lock().unwrap_or_else(|e| e.into_inner());
    let (_, sha256) = hashes.get(&(Arc::as_ptr(batch) as usize))?;
    Some(sha256.clone())
}

struct Writer<'a> {
    zip: ZipWriter<&'a mut BufWriter<File>>,
    parts: BTreeMap<String, String>,
}

impl Writer<'_> {
    fn part(
        &mut self,
        name: &str,
        zip64: bool,
        write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> Result<String, Error> {
        // A fixed time keeps the bytes of identical documents identical.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(DateTime::default())
            .large_file(zip64);
        self.zip.start_file(name, options).map_err(unwritten)?;
        let mut out = Hashing::new(&mut self.zip);
        write(&mut out).map_err(|e| unwritten(e.into()))?;
        let sha256 = hex(out.hasher);
        self.parts.insert(name.into(), sha256.clone());
        Ok(sha256)
    }

    fn json(&mut self, name: &str, value: &impl Serialize) -> Result<String, Error> {
        let mut text =
            serde_json::to_vec_pretty(value).map_err(|e| unwritten(io::Error::from(e).into()))?;
        text.push(b'\n');
        if text.len() as u64 > MAX_JSON {
            return Err(Error::Format(format!(
                "{name} would be larger than a CostCraft file allows, so nothing was saved"
            )));
        }
        self.part(name, false, |out| out.write_all(&text))
    }
}

fn unwritten(e: ZipError) -> Error {
    Error::Format(format!("the file could not be written: {e}"))
}

fn write_package(
    document: &Document,
    mut old: Option<Package>,
    out: &mut BufWriter<File>,
) -> Result<Stamp, Error> {
    let state = document.state();
    let mut writer = Writer {
        zip: ZipWriter::new(out),
        parts: BTreeMap::new(),
    };
    writer.json("model.json", &state.model)?;
    writer.json("state.json", &state_file(state))?;
    writer.json("journal.json", &document.journal())?;
    writer.part("metrics.csv", false, |out| write_metrics(out, state))?;

    let mut batches = Vec::with_capacity(state.batches.len());
    for (at, batch) in state.batches.iter().enumerate() {
        let part = format!("ledger/{}.csv", at + 1);
        if !copy_part(&mut writer, old.as_mut(), batch, &part)? {
            let sha256 = writer.part(&part, text_size(&batch.lines) >= ZIP64_FROM, |out| {
                write_lines(out, &batch.lines)
            })?;
            remember_hash(batch, sha256);
        }
        batches.push(BatchPart {
            part,
            lines: batch.lines.len(),
            batch: batch.clone(),
        });
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        app_version: env!("CARGO_PKG_VERSION").into(),
        revision: document.revision(),
        content: content_hash(&writer.parts),
        parts: std::mem::take(&mut writer.parts),
        batches,
    };
    let sha256_of_manifest = writer.json(MANIFEST, &manifest)?;
    writer.zip.finish().map_err(unwritten)?;
    Ok(Stamp { sha256_of_manifest })
}

/// Copies a part that the old file already holds, still compressed. It is read through first:
/// the disk may have damaged it since the file was opened, and memory still has it whole.
fn copy_part(
    writer: &mut Writer,
    old: Option<&mut Package>,
    batch: &Arc<Batch>,
    part: &str,
) -> Result<bool, Error> {
    let Some((old, sha256)) = old.zip(known_hash(batch)) else {
        return Ok(false);
    };
    let Some(same) = old
        .manifest
        .batches
        .iter()
        .find(|b| b.batch.id == batch.id && old.manifest.parts.get(&b.part) == Some(&sha256))
    else {
        return Ok(false);
    };
    match read_entry(&mut old.archive, &same.part, u64::MAX, |_| Ok(())) {
        Ok(((), found)) if found == sha256 => {}
        _ => return Ok(false),
    }
    let Ok(entry) = old.archive.by_name(&same.part) else {
        return Ok(false);
    };
    writer
        .zip
        .raw_copy_file_rename(entry, part)
        .map_err(unwritten)?;
    writer.parts.insert(part.into(), sha256);
    Ok(true)
}

fn state_file(state: &State) -> StateFile {
    let mut closed_models: Vec<Arc<Model>> = Vec::new();
    let closings = state.closings.iter().map(|((version, period), closing)| {
        let known = closed_models
            .iter()
            .position(|m| Arc::ptr_eq(m, &closing.model) || *m == closing.model);
        ClosingRow {
            version: version.clone(),
            period: *period,
            model: known.unwrap_or_else(|| {
                closed_models.push(closing.model.clone());
                closed_models.len() - 1
            }),
            author: closing.author.clone(),
            at: closing.at.clone(),
        }
    });
    let closings = closings.collect();
    StateFile {
        versions: state.versions.clone(),
        rates: state.rates.iter().map(|(k, r)| (k.clone(), *r)).collect(),
        closed_models,
        closings,
        scenarios: state.scenarios.clone(),
        reports: state.reports.clone(),
    }
}

fn write_metrics(out: &mut dyn Write, state: &State) -> io::Result<()> {
    let mut csv = csv::Writer::from_writer(out);
    csv.write_record(METRICS_HEADER)?;
    for (key, table) in &state.metrics {
        let period = key.period.to_string();
        for ((object, to), value) in table.iter() {
            let to = to.as_deref().unwrap_or("");
            let value = value.to_string();
            csv.write_record([&key.metric, &key.version, &period, object, to, &value])?;
        }
    }
    csv.flush()
}

/// An upper bound for the text of a ledger part, to know whether it needs ZIP64.
fn text_size(lines: &Lines) -> usize {
    let column = |c: &Column| -> usize {
        let sizes: Vec<usize> = c.values().iter().map(|v| 2 * v.len() + 3).collect();
        c.codes().iter().map(|code| sizes[*code as usize]).sum()
    };
    // A row number has up to 10 digits and an amount up to 42 characters.
    1024 + lines.len() * 56
        + column(&lines.currencies)
        + lines.dimensions.values().map(column).sum::<usize>()
}

fn write_lines(out: &mut dyn Write, lines: &Lines) -> io::Result<()> {
    let mut csv = csv::WriterBuilder::new()
        .buffer_capacity(1 << 16)
        .from_writer(out);
    csv.write_record(
        LEDGER_HEADER
            .into_iter()
            .chain(lines.dimensions.keys().map(String::as_str)),
    )?;
    for line in 0..lines.len() {
        csv.write_field(lines.rows[line].to_string())?;
        csv.write_field(lines.amounts[line].to_string())?;
        csv.write_field(lines.currencies.get(line))?;
        for column in lines.dimensions.values() {
            csv.write_field(column.get(line))?;
        }
        csv.write_record(None::<&[u8]>)?;
    }
    csv.flush()
}
