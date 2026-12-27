//! What a delivered report says, in every form.

use costcraft_core::*;
use costcraft_io::*;

struct Delivered {
    runs: Vec<Run>,
    answers: Vec<Answer>,
}

fn deliver(document: &Document) -> Delivered {
    let state = document.state();
    let keys: Vec<RunKey> = (1..=3)
        .map(|month| RunKey {
            version: "actuals".into(),
            period: Period::new(2026, month).unwrap(),
            scenario: None,
        })
        .collect();
    let calculate =
        |keys: &[RunKey]| -> Vec<Run> { keys.iter().map(|k| run(state, k).unwrap()).collect() };
    let runs = calculate(&keys);
    let answers = state
        .reports
        .iter()
        .map(|report| {
            let against = report.against.as_ref().map_or(vec![], |a| a.keys(&keys));
            let against = calculate(&against);
            report
                .answer(
                    state,
                    &runs.iter().collect::<Vec<_>>(),
                    &against.iter().collect::<Vec<_>>(),
                )
                .unwrap()
        })
        .collect();
    Delivered { runs, answers }
}

fn sample() -> Document {
    sample_document(2000)
}

#[test]
fn the_page_stands_alone_and_shows_every_report() {
    let mut document = sample();
    let mut report = document.state().reports[0].clone();
    report.id = "odd".into();
    report.name = "<script>alert('x')</script> & more".into();
    let put = Command::PutReport {
        report,
        position: Some(0),
    };
    document.apply(vec![put], "", "", None).unwrap();
    let d = deliver(&document);
    let folder = match std::env::var_os("COSTCRAFT_REPORTS") {
        Some(kept) => kept.into(),
        None => tempfile::tempdir().unwrap().keep(),
    };
    let path = folder.join("reports.html");
    let runs: Vec<&Run> = d.runs.iter().collect();
    export_reports_html(&runs, &d.answers, &path).unwrap();
    let page = std::fs::read_to_string(&path).unwrap();
    assert!(!page.contains("<script"), "text is escaped");
    assert!(page.contains("&lt;script&gt;"));
    for outside in ["http://", "https://", "url(", "@import", "NaN", "inf"] {
        assert!(!page.contains(outside), "{outside}");
    }
    assert_eq!(page.matches("<section").count(), d.answers.len());
    assert!(page.matches("<svg").count() >= 6);
    for tag in [
        "section", "table", "tr", "td", "svg", "text", "rect", "title",
    ] {
        let open =
            page.matches(&format!("<{tag}>")).count() + page.matches(&format!("<{tag} ")).count();
        assert_eq!(open, page.matches(&format!("</{tag}>")).count(), "{tag}");
    }
    export_reports_xlsx(&runs, &d.answers, &folder.join("reports.xlsx")).unwrap();
    if std::env::var_os("COSTCRAFT_REPORTS").is_none() {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn the_workbook_has_a_sheet_and_a_chart_for_each_report() {
    use calamine::{Data, Reader};
    let d = deliver(&sample());
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("r.xlsx");
    let runs: Vec<&Run> = d.runs.iter().collect();
    export_reports_xlsx(&runs, &d.answers, &path).unwrap();
    let mut book = calamine::open_workbook_auto(&path).unwrap();
    let names = book.sheet_names();
    assert_eq!(names.len(), d.answers.len() + 1);
    for (answer, name) in d.answers.iter().zip(&names[1..]) {
        let sheet = book.worksheet_range(name).unwrap();
        // The outermost rows add up to the total, as written.
        let tops: Vec<usize> = (0..answer.pivot.rows.len())
            .filter(|r| answer.pivot.rows[*r].depth == 0)
            .collect();
        let number = |row: usize| match sheet.get_value((row as u32, 1)) {
            Some(Data::Float(v)) => *v,
            Some(Data::Int(v)) => *v as f64,
            other => panic!("{name} row {row}: {other:?}"),
        };
        if answer.report.show == Show::Amounts {
            let sum: f64 = tops.iter().map(|r| number(r + 1)).sum();
            let total = number(answer.pivot.rows.len() + 1);
            assert!((sum - total).abs() < 0.001, "{name}: {sum} {total}");
        }
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let charts = (0..zip.len())
        .filter(|i| {
            let part = zip.by_index(*i).unwrap();
            part.name().unwrap().starts_with("xl/charts/chart")
        })
        .count();
    let flat = d.answers.iter().filter(|a| a.levels.len() == 1).count();
    assert_eq!(charts, flat);
}

#[test]
fn the_flat_file_counts_nothing_twice() {
    let d = deliver(&sample());
    let folder = tempfile::tempdir().unwrap();
    let answer = d.answers.iter().find(|a| a.levels.len() == 2).unwrap();
    let path = folder.path().join("r.csv");
    export_report_csv(answer, &path).unwrap();
    let mut csv = csv::Reader::from_path(&path).unwrap();
    assert_eq!(csv.headers().unwrap().len(), 2 + answer.columns().len());
    let mut sum = Decimal::ZERO;
    for row in csv.records() {
        let row = row.unwrap();
        // Only the rest, added together, has nothing below it.
        assert!(!row[1].is_empty() || row[0].ends_with("others"), "{row:?}");
        sum += row[3].parse::<Decimal>().unwrap();
    }
    assert_eq!(sum, answer.pivot.totals[1]);
    let ledger: Decimal = d.runs.iter().map(|r| r.ledger_total).sum();
    assert_eq!(sum, ledger.round(2));
}

#[test]
fn a_comparison_with_nothing_shows_no_growth() {
    let d = deliver(&sample());
    let answer = d
        .answers
        .iter()
        .find(|a| a.report.against == Some(Against::PreviousPeriods))
        .unwrap();
    assert!(!answer.pivot.compares);
    assert!(answer.notes[0].contains("2025-10"), "{:?}", answer.notes);
}

#[test]
fn reports_are_saved_with_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.costcraft");
    let document = sample();
    assert!(document.state().reports.len() > 5);
    save(&document, &path, None).unwrap();
    assert_eq!(open(&path).unwrap().document.state(), document.state());
}

/// All the text of the parts of a workbook whose names start so.
fn parts(path: &std::path::Path, start: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut out = String::new();
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).unwrap();
        if part.name().unwrap().starts_with(start) {
            std::io::Read::read_to_string(&mut part, &mut out).unwrap();
        }
    }
    out
}

#[test]
fn names_never_become_formulas_or_stop_a_workbook() {
    let d = deliver(&sample());
    let folder = tempfile::tempdir().unwrap();
    let runs: Vec<&Run> = d.runs.iter().collect();
    let formula = "=HYPERLINK(\"http://example.test\")";
    let names = ["Cost!A1", "=Contents!$C$2", "=(1+1)", formula, "a!b"];
    let long = "x".repeat(40_000);
    for (i, name) in names.into_iter().chain([long.as_str()]).enumerate() {
        let mut answer = d.answers[0].clone();
        answer.report.name = name.into();
        answer.filters = vec![long.clone()];
        let path = folder.path().join(format!("{i}.xlsx"));
        export_reports_xlsx(&runs, &[answer], &path).unwrap();
        let charts = parts(&path, "xl/charts/chart");
        let title = charts.split("<c:plotArea>").next().unwrap();
        assert!(!title.contains("<c:f>"), "{name}: {title}");
        assert!(!parts(&path, "xl/worksheets/").contains("<f>"), "{name}");
    }
    let mut answer = d.answers[0].clone();
    assert!(answer.report.analysis.columns.is_some());
    answer.pivot.columns[0].name = formula.into();
    let path = folder.path().join("a.csv");
    export_report_csv(&answer, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"'=HYPERLINK"), "{text}");
}

#[test]
fn a_chart_shows_every_month_and_no_nonsense() {
    let d = deliver(&sample());
    let folder = tempfile::tempdir().unwrap();
    let runs: Vec<&Run> = d.runs.iter().collect();
    let by_month = |months: usize, cell: Decimal| {
        let mut answer = d.answers[0].clone();
        assert!(answer.report.analysis.columns.as_ref().unwrap().is_time());
        let start = Period::new(2026, 1).unwrap();
        answer.pivot.columns = (0..months as i32)
            .map(|i| start.plus(i).unwrap().to_string())
            .map(|m| Member {
                key: Key::Value(m.clone()),
                name: m,
            })
            .collect();
        for row in &mut answer.pivot.rows {
            row.cells = vec![cell; months];
        }
        let all = Decimal::from_units(answer.pivot.rows.len() as i64);
        answer.pivot.totals = vec![if cell.is_zero() { cell } else { all }; months];
        answer
    };
    let path = folder.path().join("a.xlsx");
    export_reports_xlsx(&runs, &[by_month(30, Decimal::from_units(1))], &path).unwrap();
    // From the second column to the one of the thirtieth month.
    let charts = parts(&path, "xl/charts/chart");
    assert!(charts.contains("$B$2:$AE$2"), "{charts}");

    // An invoice and its credit note cancel out in every month but one, where the axis is.
    let mut zero = by_month(3, Decimal::ZERO);
    zero.report.show = Show::ShareOfColumn;
    zero.pivot.rows[0].cells[1] = Decimal::from_units(5);
    let path = folder.path().join("a.html");
    export_reports_html(&runs, &[zero], &path).unwrap();
    let page = std::fs::read_to_string(&path).unwrap();
    assert!(page.contains("<svg"));
    assert!(!page.contains("NaN") && !page.contains("inf"), "{page}");
}
