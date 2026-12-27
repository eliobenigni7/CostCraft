//! Delivered tables add up, proposals and templates come back.

use std::fs;

use calamine::{Data, Reader, Xlsx, open_workbook};
use costcraft_core::*;
use costcraft_io::{
    Error, Proposal, export_csv, export_xlsx, read_proposal, read_template, sample_document,
    write_proposal, write_template,
};

fn runs(document: &Document) -> Vec<Run> {
    (1..=3)
        .map(|month| {
            let key = RunKey {
                version: "actuals".into(),
                period: Period::new(2026, month).unwrap(),
                scenario: None,
            };
            run(document.state(), &key).unwrap()
        })
        .collect()
}

fn cents(cell: &Data) -> i64 {
    match cell {
        Data::Float(f) => {
            let cents = f * 100.0;
            assert!(
                (cents - cents.round()).abs() < 1e-4,
                "{f} has no more than cents"
            );
            cents.round() as i64
        }
        other => panic!("{other:?} is not a number"),
    }
}

/// Sheets of the export as rows of cells.
fn read_book(path: &std::path::Path) -> Vec<(String, Vec<Vec<Data>>)> {
    let mut book: Xlsx<_> = open_workbook(path).unwrap();
    book.sheet_names()
        .into_iter()
        .map(|name| {
            let range = book.worksheet_range(&name).unwrap();
            (name, range.rows().map(<[Data]>::to_vec).collect())
        })
        .collect()
}

#[test]
fn every_exported_table_adds_up() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.xlsx");
    let document = sample_document(700);
    let runs = runs(&document);
    let runs: Vec<&Run> = runs.iter().collect();
    export_xlsx(&runs, &path).unwrap();
    let book = read_book(&path);
    let names: Vec<&str> = book.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Reconciliation",
            "Cost items",
            "Towers",
            "Applications",
            "Business units",
            "Unallocated",
            "Moves",
            "Rules",
            "Warnings",
            "About"
        ]
    );
    let ledger: Decimal = ledger_total(&runs).round(2);
    let ledger = (ledger.to_f64() * 100.0).round() as i64;

    let reconciliation = &book[0].1;
    assert_eq!(reconciliation.len(), 6);
    for row in &reconciliation[1..] {
        assert_eq!(cents(&row[1]) + cents(&row[2]), cents(&row[3]), "{row:?}");
        assert_eq!(cents(&row[3]) + cents(&row[4]), ledger, "{row:?}");
    }
    for (at, (name, rows)) in book[1..5].iter().enumerate() {
        let body = &rows[1..rows.len() - 3];
        let last = &rows[rows.len() - 3..];
        for column in 4..11 {
            let level = |row: &Vec<Data>| match row[3] {
                Data::Float(f) => f as usize,
                _ => panic!(),
            };
            let top: i64 = body
                .iter()
                .filter(|r| level(r) == 1)
                .map(|r| cents(&r[column]))
                .sum();
            assert_eq!(top, cents(&last[0][column]), "{name} {column}");
            // Parents are the sum of the rows right below them.
            for (row, line) in body
                .iter()
                .enumerate()
                .filter(|(_, r)| r[2] == Data::String("group".into()))
            {
                let below: i64 = body[row + 1..]
                    .iter()
                    .take_while(|r| level(r) > level(line))
                    .map(|r| cents(&r[column]))
                    .sum();
                assert_eq!(below, cents(&line[column]), "{line:?}");
            }
        }
        assert_eq!(
            cents(&last[0][8]),
            cents(&reconciliation[at + 2][3]),
            "{name}"
        );
        assert_eq!(cents(&last[2][8]), ledger, "{name}");
    }
    let (_, stopped) = &book[5];
    let sum: i64 = stopped[1..stopped.len() - 1]
        .iter()
        .map(|r| cents(&r[6]))
        .sum();
    assert_eq!(sum, cents(&stopped[stopped.len() - 1][6]));
    assert!(book[8].1.len() > 1, "the sample has warnings");
}

#[test]
fn csv_text_cannot_become_a_formula() {
    let folder = tempfile::tempdir().unwrap();
    let mut document = sample_document(300);
    let mut object = document.state().model.objects["AP-CRM"].clone();
    object.name = "=HYPERLINK(\"http://x\")".into();
    let mut credit = document.state().model.objects["AP-ERP"].clone();
    credit.name = "-2+3".into();
    let commands = [object, credit].map(|object| Command::PutObject { object });
    document.apply(commands.to_vec(), "test", "", None).unwrap();
    let runs = runs(&document);
    let names = export_csv(&[&runs[2]], &folder.path().join("new/folder")).unwrap();
    assert_eq!(names.len(), 10);
    assert_eq!(names[3], "tier-3-applications.csv");
    let mut negatives = 0;
    for name in names {
        let path = folder.path().join("new/folder").join(name);
        let mut reader = csv::Reader::from_path(path).unwrap();
        for cell in reader.records().flat_map(|r| {
            let record = r.unwrap();
            record.iter().map(str::to_string).collect::<Vec<_>>()
        }) {
            assert!(!cell.starts_with(['=', '+', '@']), "{cell}");
            if cell.starts_with('-') {
                assert!(cell.parse::<f64>().is_ok(), "{cell}");
                negatives += 1;
            }
        }
    }
    assert!(negatives > 0, "numbers keep their sign");
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let folder = tempfile::tempdir().unwrap();
    let mut document = sample_document(300);
    let good = runs(&document);
    let new = folder.path().join("new");
    assert!(export_csv(&[], &new).is_err());
    assert!(!new.exists());
    // No file system takes a name this long, and two tables come before this one.
    let tier = Tier {
        id: "towers".into(),
        name: "x".repeat(400),
    };
    let command = Command::PutTier {
        tier,
        position: None,
    };
    document.apply(vec![command], "test", "", None).unwrap();
    let bad = &runs(&document)[2];
    assert!(export_csv(&[bad], &new.join("below")).is_err());
    assert!(!new.exists());
    fs::create_dir(&new).unwrap();
    assert!(export_csv(&[bad], &new).is_err());
    assert_eq!(fs::read_dir(&new).unwrap().count(), 0, "still there, empty");

    // A folder that holds anything, an older export too, is left as it is.
    export_csv(&[&good[0]], &new).unwrap();
    let before = fs::read(new.join("moves.csv")).unwrap();
    let message = export_csv(&[&good[1]], &new).unwrap_err().to_string();
    assert!(message.contains("empty"), "{message}");
    assert_eq!(fs::read(new.join("moves.csv")).unwrap(), before);
    // A file in the place of the folder.
    assert!(export_csv(&[&good[0]], &new.join("moves.csv/below")).is_err());
}

#[test]
fn a_formula_cannot_start_after_a_semicolon() {
    let folder = tempfile::tempdir().unwrap();
    let mut document = sample_document(300);
    let mut object = document.state().model.objects["AP-CRM"].clone();
    object.name = "CRM;=1+1;\"@x\"\t+2; -3".into();
    let command = Command::PutObject { object };
    document.apply(vec![command], "test", "", None).unwrap();
    let out = folder.path().join("out");
    export_csv(&[&runs(&document)[2]], &out).unwrap();
    let text = fs::read_to_string(out.join("tier-3-applications.csv")).unwrap();
    assert!(
        text.contains("\"CRM;'=1+1;\"\"'@x\"\"\t'+2; -3\",\"AP-CRM\""),
        "{text}"
    );
}

#[test]
fn periods_without_a_tier_complete_the_ledger_total() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.xlsx");
    let mut document = sample_document(300);
    // January is closed, and its model keeps four tiers.
    let tier = Tier {
        id: "products".into(),
        name: "Products".into(),
    };
    let command = Command::PutTier {
        tier,
        position: None,
    };
    document.apply(vec![command], "test", "", None).unwrap();
    let runs = runs(&document);
    export_xlsx(&runs.iter().collect::<Vec<_>>(), &path).unwrap();
    let book = read_book(&path);
    let ledger = cents(&book[0].1[1][6]);
    let january = (runs[0].ledger_total.to_f64() * 100.0).round() as i64;
    for (at, row) in book[0].1[1..].iter().enumerate() {
        let without = cents(&row[5]);
        assert_eq!(cents(&row[3]) + cents(&row[4]) + without, ledger, "{row:?}");
        assert_eq!(cents(&row[6]), ledger);
        assert!((without - if at == 5 { january } else { 0 }).abs() <= 1);
    }
    let (name, rows) = &book[5];
    assert_eq!(name, "Products");
    let last = &rows[rows.len() - 2..];
    assert_eq!(last[0][0], Data::String("Periods without this tier".into()));
    assert_eq!(cents(&last[0][8]), cents(&book[0].1[6][5]));
    assert_eq!(cents(&last[1][8]), ledger);
}

#[test]
fn an_object_that_changed_tier_is_counted_where_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.xlsx");
    let mut document = sample_document(300);
    // January is closed, with the offices still in the first tier.
    let mut object = document.state().model.objects["CI-OFFICES"].clone();
    object.tier = "towers".into();
    let rule = document
        .state()
        .model
        .assignment_rules
        .iter()
        .find(|r| r.id == "as-6520")
        .unwrap()
        .clone();
    let rule = AssignmentRule {
        to: Placement::Object("CI-ROOMS".into()),
        ..rule
    };
    let commands = vec![
        Command::RemoveAllocationRule {
            id: "al-offices".into(),
        },
        Command::PutAssignmentRule {
            rule,
            position: None,
        },
        Command::PutObject { object },
    ];
    document.apply(commands, "test", "", None).unwrap();
    let runs = runs(&document);
    export_xlsx(&runs.iter().collect::<Vec<_>>(), &path).unwrap();
    let book = read_book(&path);
    for (tier, (_, rows)) in book[1..5].iter().enumerate() {
        let total = &rows[rows.len() - 3];
        let arrived = cents(&book[0].1[tier + 2][3]);
        assert_eq!(cents(&total[8]), arrived);
        let row = rows
            .iter()
            .find(|r| r[1] == Data::String("CI-OFFICES".into()));
        match tier {
            0 => assert!(cents(&row.unwrap()[8]) > 0),
            1 => assert_eq!(cents(&row.unwrap()[8]), 0),
            _ => assert!(row.is_none()),
        }
        // Charges and credits of the tier, against its cost: a cent per column at most.
        let sum = cents(&total[4]) + cents(&total[5]);
        assert!((sum - arrived).abs() <= 1, "{sum} {arrived}");
    }
}

#[test]
fn proposals_are_written_once_and_read_back() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("p.json");
    let proposal = Proposal {
        title: "Classify card purchases".into(),
        author: "agent".into(),
        reason: "They match no rule".into(),
        evidence: vec!["35 lines".into()],
        unsure: vec![],
        revision: 7,
        model: "Larkfield".into(),
        commands: vec![
            Command::RemoveObject { id: "X".into() },
            Command::SetRate {
                version: "actuals".into(),
                period: "2026-04".parse().unwrap(),
                currency: "USD".into(),
                rate: Some("0.92".parse().unwrap()),
            },
        ],
    };
    write_proposal(&proposal, &path).unwrap();
    assert_eq!(read_proposal(&path).unwrap(), proposal);
    // Proposals written before the model was named still open.
    let older = fs::read_to_string(&path)
        .unwrap()
        .replace("\"model\": \"Larkfield\",", "");
    fs::write(folder.path().join("older.json"), older).unwrap();
    let older = read_proposal(&folder.path().join("older.json")).unwrap();
    assert_eq!((older.model.as_str(), older.revision), ("", 7));
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        write_proposal(&proposal, &path),
        Err(Error::File { .. })
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::write(&path, vec![b' '; (16 << 20) + 1]).unwrap();
    assert!(matches!(read_proposal(&path), Err(Error::Format(m)) if m.contains("16 MiB")));
}

#[test]
fn a_template_leaves_the_client_behind() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("t.json");
    let model = sample_document(10).state().model.clone();
    let (dropped, values) = write_template(&model, false, &path).unwrap();
    assert!(dropped[0].contains("60 cost objects"), "{dropped:?}");
    assert!(values.contains(&"6800 Penalties".to_string()), "{values:?}");
    let read = read_template(&path).unwrap();
    assert!(read.objects.is_empty());
    assert!(!fs::read_to_string(&path).unwrap().contains("Larkfield"));

    write_template(&model, true, &path).unwrap();
    assert_eq!(read_template(&path).unwrap(), *model);
    let newer = fs::read_to_string(&path)
        .unwrap()
        .replace("\"costcraft_template\": 1", "\"costcraft_template\": 2");
    fs::write(&path, newer).unwrap();
    assert!(matches!(read_template(&path), Err(Error::Format(_))));
}
