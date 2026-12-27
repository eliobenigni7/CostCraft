//! The synthetic company calculates cleanly and has something to explain.

use costcraft_core::*;
use costcraft_io::sample_document;

fn runs(document: &Document) -> Vec<(RunKey, Run)> {
    let mut out = Vec::new();
    for (version, scenario) in [
        ("actuals", None),
        ("budget", None),
        ("actuals", Some("cloud-growth")),
    ] {
        for month in 1..=3 {
            let key = RunKey {
                version: version.into(),
                period: Period::new(2026, month).unwrap(),
                scenario: scenario.map(Into::into),
            };
            let run = run(document.state(), &key).unwrap();
            assert_eq!(run.check(), Vec::<String>::new(), "{key:?}");
            out.push((key, run));
        }
    }
    out
}

fn percent(part: Decimal, whole: Decimal) -> f64 {
    100.0 * part.to_f64() / whole.to_f64()
}

#[test]
fn every_run_reconciles_and_leaves_something_to_explain() {
    let document = sample_document(3000);
    assert!(document.undo_label().is_none());
    for (key, run) in runs(&document) {
        let table = unallocated_table(&[&run]);
        for row in &table {
            println!("{key:?} {row:?}");
        }
        println!("{:?}", run.warnings);
        let stopped: Decimal = table.iter().map(|r| r.amount).sum();
        let share = percent(stopped, run.ledger_total);
        println!("{key:?} {} {share:.2}%", run.ledger_total);
        if key.version == "actuals" {
            assert!((3.0..6.0).contains(&share), "{key:?}: {share}%");
            for reason in [
                Reason::NoMatch,
                Reason::Excluded,
                Reason::NoTarget,
                Reason::UnknownValue,
                Reason::MissingDriver,
                Reason::HeldBack,
            ] {
                assert!(table.iter().any(|r| r.reason == reason), "{reason:?}");
            }
            assert!(run.warnings.iter().any(|w| w.missing.len() == 2));
        }
    }
}

#[test]
fn any_size_is_valid_and_repeatable() {
    for lines in [0, 1, 40, 700] {
        let document = sample_document(lines);
        assert_eq!(document.state(), sample_document(lines).state());
        let batch = document
            .state()
            .batches
            .iter()
            .find(|b| b.version == "actuals")
            .unwrap();
        assert_eq!(batch.lines.len(), lines);
        if lines > 100 {
            runs(&document);
        }
    }
}
