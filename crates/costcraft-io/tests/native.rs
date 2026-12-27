//! The native file: nothing lost, nothing guessed, nothing overwritten by accident.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use costcraft_core::*;
use costcraft_io::{Error, open, sample_document, save};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn rename(document: &mut Document, name: &str) {
    let mut settings = document.state().model.settings.clone();
    settings.name = name.into();
    document
        .apply(vec![Command::SetSettings { settings }], "test", "now", None)
        .unwrap();
}

fn names(bytes: &[u8]) -> Vec<String> {
    let archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    archive.file_names().map(|n| n.unwrap().into()).collect()
}

/// The package again, with some entries changed, dropped (`None`) or added.
fn rebuild(bytes: &[u8], edit: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>, extra: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for at in 0..archive.len() {
        let mut entry = archive.by_index(at).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut content = Vec::new();
        entry.read_to_end(&mut content).unwrap();
        if let Some(content) = edit(&name, content) {
            out.start_file(name, SimpleFileOptions::default()).unwrap();
            out.write_all(&content).unwrap();
        }
    }
    if !extra.is_empty() {
        out.start_file(extra, SimpleFileOptions::default()).unwrap();
        out.write_all(b"anything").unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn message(path: &Path, bytes: &[u8]) -> String {
    fs::write(path, bytes).unwrap();
    match open(path).unwrap_err() {
        Error::Format(message) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_document_comes_back_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let document = sample_document(500);
    let stamp = save(&document, &path, None).unwrap();
    let opened = open(&path).unwrap();
    assert_eq!(opened.stamp, stamp);
    assert_eq!(opened.document.state(), document.state());
    assert_eq!(opened.document.journal(), document.journal());
    assert_eq!(opened.document.revision(), document.revision());
    // Nothing but the file is left behind.
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

#[test]
fn odd_text_survives() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let mut document = sample_document(5);
    let mut batch = Batch::clone(&document.state().batches[0]);
    batch.id = "odd, \"id\"".into();
    batch.lines = Lines::default();
    let mut currency = ColumnBuilder::default();
    let mut text = ColumnBuilder::default();
    for (row, value) in ["a;\"b\",\r\nc", "è — 漢字", "", "=1+1", "è — 漢字"]
        .iter()
        .enumerate()
    {
        batch.lines.rows.push(row as u32);
        batch
            .lines
            .amounts
            .push(Decimal::from_raw(-1 - row as i128));
        currency.push("EUR");
        text.push(value);
    }
    batch.lines.currencies = currency.finish();
    batch.lines.dimensions = [("description".to_string(), text.finish())].into();
    let command = Command::AddBatch {
        batch: batch.into(),
    };
    document.apply(vec![command], "test", "", None).unwrap();
    save(&document, &path, None).unwrap();
    assert_eq!(open(&path).unwrap().document.state(), document.state());
}

#[test]
fn equal_documents_give_equal_bytes() {
    let folder = tempfile::tempdir().unwrap();
    let (a, b, c) = (
        folder.path().join("a"),
        folder.path().join("b"),
        folder.path().join("c"),
    );
    let mut document = sample_document(500);
    save(&document, &a, None).unwrap();
    save(&open(&a).unwrap().document, &b, None).unwrap();
    assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());

    // The ledger parts of `a` are copied, under new names because the first import went away;
    // those of `c` are compressed again. No one can tell.
    let id = document.state().batches[0].id.clone();
    document
        .apply(vec![Command::RemoveBatch { id }], "test", "now", None)
        .unwrap();
    save(&document, &a, None).unwrap();
    save(&document, &c, None).unwrap();
    assert_eq!(fs::read(&a).unwrap(), fs::read(&c).unwrap());
    assert_eq!(open(&a).unwrap().document.state(), document.state());
}

#[test]
fn a_file_changed_by_someone_else_is_not_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let mut mine = sample_document(50);
    let first = save(&mine, &path, None).unwrap();

    let mut theirs = open(&path).unwrap().document;
    rename(&mut theirs, "Theirs");
    let second = save(&theirs, &path, Some(&first)).unwrap();
    rename(&mut mine, "Mine");
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        save(&mine, &path, Some(&first)),
        Err(Error::ChangedOnDisk(_))
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    save(&mine, &path, Some(&second)).unwrap();

    // Replaced by something else altogether, then gone.
    fs::write(&path, "not a package").unwrap();
    assert!(matches!(
        save(&mine, &path, Some(&second)),
        Err(Error::ChangedOnDisk(_))
    ));
    fs::remove_file(&path).unwrap();
    save(&mine, &path, Some(&second)).unwrap();
    assert_eq!(open(&path).unwrap().document.state(), mine.state());
}

#[test]
fn damage_is_reported_and_never_opened_in_part() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    save(&sample_document(60), &path, None).unwrap();
    let good = fs::read(&path).unwrap();

    for at in (0..good.len()).step_by(good.len() / 60) {
        message(&path, &good[..at]);
    }
    // A flipped bit is either found or falls on something that changes nothing, such as a time.
    let expected = open_bytes(&path, &good).unwrap();
    let mut refused = 0;
    for at in (0..good.len()).step_by(good.len() / 200) {
        let mut bad = good.clone();
        bad[at] ^= 0x10;
        match open_bytes(&path, &bad) {
            Ok(document) => assert_eq!(document.state(), expected.state(), "byte {at}"),
            Err(_) => refused += 1,
        }
    }
    assert!(refused > 170, "{refused}");
}

fn open_bytes(path: &Path, bytes: &[u8]) -> Result<Document, Error> {
    fs::write(path, bytes).unwrap();
    open(path).map(|o| o.document)
}

#[test]
fn a_changed_or_missing_part_is_named() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    save(&sample_document(60), &path, None).unwrap();
    let good = fs::read(&path).unwrap();
    for name in names(&good) {
        let gone = rebuild(&good, |n, c| (n != name).then_some(c), "");
        assert!(message(&path, &gone).contains(&name), "{name}");
        let longer = |n: &str, mut content: Vec<u8>| {
            if n == name {
                // Still valid CSV and JSON, so that only the hash can tell.
                content.push(b'\n');
            }
            Some(content)
        };
        let changed = rebuild(&good, longer, "");
        if name != "manifest.json" {
            assert!(message(&path, &changed).contains(&name), "{name}");
        }
    }
    let extended = rebuild(&good, |_, c| Some(c), "future/part.bin");
    assert!(open_bytes(&path, &extended).is_ok());
    let newer = rebuild(
        &good,
        |n, c| {
            let text = String::from_utf8(c).unwrap();
            Some(match n {
                "manifest.json" => text
                    .replace("\"format_version\": 2", "\"format_version\": 3, \"x\": 1")
                    .into_bytes(),
                _ => text.into_bytes(),
            })
        },
        "",
    );
    assert!(message(&path, &newer).contains("format version 3"));
}

#[test]
fn bombs_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("manifest.json", SimpleFileOptions::default())
        .unwrap();
    let zeros = vec![b' '; 1 << 20];
    for _ in 0..100 {
        zip.write_all(&zeros).unwrap();
    }
    let bomb = zip.finish().unwrap().into_inner();
    assert!(bomb.len() < 1 << 20);
    assert!(message(&path, &bomb).contains("expand"));

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for at in 0..10_001 {
        zip.start_file(format!("{at}"), SimpleFileOptions::default())
            .unwrap();
    }
    assert!(message(&path, &zip.finish().unwrap().into_inner()).contains("expand"));

    // A size that is declared small does not let more through.
    let mut lying = ZipWriter::new(Cursor::new(Vec::new()));
    lying
        .start_file("manifest.json", SimpleFileOptions::default())
        .unwrap();
    lying.write_all(&zeros).unwrap();
    let mut lying = lying.finish().unwrap().into_inner();
    let size = (1u32 << 20).to_le_bytes();
    while let Some(at) = lying.windows(4).position(|w| w == size) {
        lying[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
    }
    message(&path, &lying);
}

#[test]
fn a_part_damaged_on_disk_is_written_again_from_memory() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let good = folder.path().join("good");
    save(&sample_document(3000), &path, None).unwrap();
    let mut opened = open(&path).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let entry = archive.by_name("ledger/1.csv").unwrap();
    let at = (entry.data_start().unwrap() + entry.compressed_size() / 2) as usize;
    drop(entry);
    bytes[at] ^= 0x55;
    fs::write(&path, &bytes).unwrap();

    rename(&mut opened.document, "Changed");
    save(&opened.document, &path, Some(&opened.stamp)).unwrap();
    assert_eq!(
        open(&path).unwrap().document.state(),
        opened.document.state()
    );
    save(&opened.document, &good, None).unwrap();
    assert_eq!(fs::read(&path).unwrap(), fs::read(&good).unwrap());
}

#[test]
fn imports_that_share_a_part_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    save(&sample_document(60), &path, None).unwrap();
    let shared = rebuild(
        &fs::read(&path).unwrap(),
        |name, content| {
            let text = String::from_utf8(content).unwrap();
            Some(match name {
                "manifest.json" => text
                    .replace("\"part\": \"ledger/2.csv\"", "\"part\": \"ledger/1.csv\"")
                    .into_bytes(),
                _ => text.into_bytes(),
            })
        },
        "",
    );
    let message = message(&path, &shared);
    assert!(message.contains("share ledger/1.csv"), "{message}");
}
