//! Breakdowns worked out by hand. `oracle.rs` checks them on random models.

mod common;

use common::*;
use costcraft_core::*;

/// Two items, two towers and three applications, of which two are in a group.
///
/// Staff 1,000 (600 Acme, 400 without a tag) goes 50/50 to compute and support; hardware 300
/// (Bolt) goes to compute. Compute 800 goes 1:3 to crm and erp; support 500 goes to desk but for
/// a tenth, which is held back.
fn example() -> Document {
    let mut m = model(&["items", "towers", "apps"]);
    add(&mut m, "items", &["staff", "hardware"]);
    add(&mut m, "towers", &["compute", "support"]);
    add(&mut m, "apps", &["business", "crm", "erp", "desk"]);
    for id in ["crm", "erp"] {
        m.objects.get_mut(id).unwrap().parent = Some("business".into());
    }
    m.objects.get_mut("crm").unwrap().name = "Customer care".into();
    m.assignment_rules = vec![
        place(
            "hw",
            Condition(vec![Clause {
                dimension: "tag".into(),
                test: Test::In(vec!["bolt".into()]),
            }]),
            Placement::Object("hardware".into()),
        ),
        place(
            "rest",
            Condition::default(),
            Placement::Object("staff".into()),
        ),
    ];
    m.allocation_rules = vec![
        rule(
            "staff",
            "items",
            &["staff"],
            Method::Shares(portions(&[("compute", "50"), ("support", "50")])),
        ),
        rule(
            "hardware",
            "items",
            &["hardware"],
            Method::Shares(portions(&[("compute", "100")])),
        ),
        rule(
            "compute",
            "towers",
            &["compute"],
            Method::Shares(portions(&[("crm", "25"), ("erp", "75")])),
        ),
        rule(
            "support",
            "towers",
            &["support"],
            Method::Shares(portions(&[("desk", "90")])),
        ),
    ];
    document(
        m,
        vec![batch(
            "a",
            &[
                ("600", "Acme", "Rome"),
                ("400", "", "Rome"),
                ("300", "Bolt", "Oslo"),
            ],
        )],
    )
}

fn ask(runs: &[&Run], analysis: &Analysis) -> Pivot {
    pivot(&[Series { name: "", runs }], analysis).unwrap()
}

/// Each row as `depth name: cells`.
fn shown(p: &Pivot) -> Vec<String> {
    p.rows
        .iter()
        .map(|r| {
            let cells: Vec<String> = r.cells.iter().map(|c| c.to_string()).collect();
            format!("{} {}: {}", r.depth, r.member.name, cells.join(" "))
        })
        .collect()
}

fn axis(text: &str) -> Axis {
    text.parse().unwrap()
}

#[test]
fn cost_by_object_and_by_a_dimension_the_rules_never_use() {
    let r = calculate(&example());
    let mut q = Analysis::new("apps", vec![axis("object")]);
    q.columns = Some(axis("dimension:tag"));
    let p = ask(&[&r], &q);
    let columns: Vec<&str> = p.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(columns, ["Acme", "Bolt", "Without a value"]);
    assert_eq!(
        shown(&p),
        [
            "0 erp: 225 225 150",
            "0 desk: 270 0 180",
            "0 Customer care: 75 75 50",
            "0 Unallocated before apps: 30 0 20",
        ]
    );
    assert_eq!(p.totals, [d("600"), d("300"), d("400")]);
}

#[test]
fn rows_nest_and_every_level_adds_up() {
    let r = calculate(&example());
    let q = Analysis::new("apps", vec![axis("group"), axis("through:items")]);
    assert_eq!(
        shown(&ask(&[&r], &q)),
        [
            "0 business: 800",
            "1 staff: 500",
            "1 hardware: 300",
            "0 desk: 450",
            "1 staff: 450",
            "0 Unallocated before apps: 50",
            "1 staff: 50",
        ]
    );
}

#[test]
fn filters_keep_the_shares_and_the_rest_is_added_together() {
    let r = calculate(&example());
    let mut q = Analysis::new("apps", vec![axis("object")]);
    q.filters = vec![Filter {
        axis: axis("dimension:tag"),
        keys: vec![Key::Value("ACME".into())],
        except: false,
    }];
    q.include = Include::Allocated;
    let p = ask(&[&r], &q);
    assert_eq!(
        shown(&p),
        ["0 desk: 270", "0 erp: 225", "0 Customer care: 75"]
    );
    assert_eq!(filter_words(&[&r], &q).len(), 1);
    assert!(filter_words(&[&r], &q)[0].ends_with(": Acme"));
    q.top = Some(1);
    assert_eq!(shown(&ask(&[&r], &q)), ["0 desk: 270", "0 2 others: 300"]);
    q.filters.push(Filter {
        axis: axis("object"),
        keys: vec![Key::Value("desk".into())],
        except: true,
    });
    q.top = None;
    q.sort = SortBy::Name;
    assert_eq!(
        shown(&ask(&[&r], &q)),
        ["0 Customer care: 75", "0 erp: 225"]
    );

    let mut q = Analysis::new("apps", vec![axis("reason")]);
    q.include = Include::Unallocated;
    assert_eq!(shown(&ask(&[&r], &q)), ["0 No rule: 50"]);
}

#[test]
fn a_cell_opens_on_its_ledger_lines() {
    let r = calculate(&example());
    let q = Analysis::new("apps", vec![axis("object")]);
    let lines = |object: Key, tag: Key| -> Vec<(u32, Decimal)> {
        let at = [(axis("object"), object), (axis("dimension:tag"), tag)];
        pivot_lines(&[&r], &q, &at)
            .unwrap()
            .iter()
            .map(|(_, l)| (l.line, l.share))
            .collect()
    };
    let value = |v: &str| Key::Value(v.into());
    assert_eq!(lines(value("erp"), value("bolt")), [(2, d("225"))]);
    assert_eq!(lines(value("erp"), Key::None), [(1, d("150"))]);
    assert_eq!(lines(Key::Unallocated, value("acme")), [(0, d("30"))]);
    assert!(lines(value("desk"), value("bolt")).is_empty());
    let rest = pivot_lines(&[&r], &q, &[(axis("object"), Key::Others)]);
    assert!(rest.is_err());
}

#[test]
fn two_series_stand_side_by_side() {
    let doc = example();
    let r = calculate(&doc);
    let mut less = doc.clone();
    less.apply(
        vec![Command::RemoveAssignmentRule { id: "hw".into() }],
        "",
        "",
        None,
    )
    .unwrap();
    let before = calculate(&less);
    let mut q = Analysis::new("apps", vec![axis("object")]);
    q.sort = SortBy::Change;
    let p = pivot(
        &[
            Series {
                name: "Before",
                runs: &[&before],
            },
            Series {
                name: "After",
                runs: &[&r],
            },
        ],
        &q,
    )
    .unwrap();
    assert!(p.compares);
    // Hardware as staff: 1,300 in halves, so compute has 650 instead of 800.
    assert_eq!(
        shown(&p),
        [
            "0 desk: 585 450",
            "0 erp: 487.5 600",
            "0 Customer care: 162.5 200",
            "0 Unallocated before apps: 65 50",
        ]
    );
    assert_eq!(p.rows[1].change(), d("112.5"));
    assert_eq!(p.change(), Decimal::ZERO);
}

#[test]
fn a_breakdown_that_makes_no_sense_is_refused_with_its_reason() {
    let m = example().state().model.clone();
    let problems = |q: &Analysis| q.problems(&m).join("; ");
    let q = Analysis::new("towers", vec![axis("through:apps"), axis("dimension:nope")]);
    let text = problems(&q);
    assert!(text.contains("\"apps\" is not before \"towers\""), "{text}");
    assert!(text.contains("dimension \"nope\" does not exist"), "{text}");
    assert!(problems(&Analysis::new("gone", vec![axis("object")])).contains("\"gone\""));
    assert!(problems(&Analysis::new("apps", vec![])).contains("1 to 3"));
    let twice = Analysis::new("apps", vec![axis("object"), axis("object")]);
    assert!(problems(&twice).contains("twice"));
    assert!("dimension:".parse::<Axis>().is_err());
    for a in Axis::all(&m, "apps") {
        assert_eq!(a.to_string().parse(), Ok(a.clone()));
        assert!(Analysis::new("apps", vec![a]).problems(&m).is_empty());
    }
}

#[test]
fn delivered_figures_add_up_down_every_column() {
    let mut m = model(&["items", "apps"]);
    add(&mut m, "items", &["all"]);
    add(&mut m, "apps", &["a", "b", "c", "group"]);
    m.objects.get_mut("a").unwrap().parent = Some("group".into());
    m.objects.get_mut("b").unwrap().parent = Some("group".into());
    m.assignment_rules = vec![place(
        "x",
        Condition::default(),
        Placement::Object("all".into()),
    )];
    m.allocation_rules = vec![rule("r", "items", &["all"], by("users"))];
    let doc = document(
        m,
        vec![
            batch(
                "a",
                &[("100", "x", ""), ("100", "y", ""), ("100.01", "z", "")],
            ),
            values(
                "users",
                &[("a", None, "1"), ("b", None, "1"), ("c", None, "1")],
            ),
        ],
    );
    let r = calculate(&doc);
    let mut q = Analysis::new("apps", vec![axis("group"), axis("object")]);
    q.columns = Some(axis("dimension:tag"));
    let p = ask(&[&r], &q).deliver(2);
    assert_eq!(p.total(), d("300.01"));
    for column in 0..3 {
        let sum = |depth| -> Decimal {
            let rows = p.rows.iter().filter(|r| r.depth == depth);
            rows.map(|r| r.cells[column]).sum()
        };
        assert_eq!(sum(0), p.totals[column]);
        assert_eq!(sum(1), p.totals[column]);
    }
    // Drilling down leaves the figure that was clicked as it was.
    q.rows.pop();
    let outer: Vec<_> = p.rows.iter().filter(|r| r.depth == 0).collect();
    let alone = ask(&[&r], &q).deliver(2);
    assert_eq!(outer.len(), alone.rows.len());
    for (outer, alone) in outer.iter().zip(&alone.rows) {
        assert_eq!((&outer.member, &outer.cells), (&alone.member, &alone.cells));
    }
}

#[test]
fn a_report_survives_the_removal_of_what_it_is_about() {
    let mut doc = example();
    let reports = standard_reports(doc.state());
    assert!(reports.len() >= 4);
    let put = |report: &Report| Command::PutReport {
        report: report.clone(),
        position: None,
    };
    doc.apply(reports.iter().map(put).collect(), "", "", None)
        .unwrap();
    for report in &doc.state().reports {
        assert_eq!(
            report.analysis.problems(&doc.state().model),
            Vec::<String>::new()
        );
        let text = serde_json::to_string(report).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&text).unwrap(), *report);
    }
    let mut broken = reports[0].clone();
    broken.analysis.rows.clear();
    assert!(doc.apply(vec![put(&broken)], "", "", None).is_err());

    let gone = Command::RemoveTaxonomy {
        id: doc.state().model.taxonomies[0].id.clone(),
    };
    let mut about = reports[0].clone();
    about.analysis.rows = vec![Axis::Category(doc.state().model.taxonomies[0].id.clone())];
    doc.apply(vec![put(&about), gone], "", "", None).unwrap();
    assert!(!about.analysis.problems(&doc.state().model).is_empty());
}

#[test]
fn a_comparison_finds_its_other_side() {
    let key = |version: &str, period: &str| RunKey {
        version: version.into(),
        period: period.parse().unwrap(),
        scenario: None,
    };
    let quarter: Vec<RunKey> = ["2026-01", "2026-02", "2026-03"]
        .map(|p| key("actuals", p))
        .to_vec();
    let periods = |against: Against| -> Vec<String> {
        against
            .keys(&quarter)
            .iter()
            .map(|k| format!("{} {}", k.version, k.period))
            .collect()
    };
    assert_eq!(
        periods(Against::PreviousPeriods),
        ["actuals 2025-10", "actuals 2025-11", "actuals 2025-12"]
    );
    // A month without data does not make the two sides share one.
    let gap = [quarter[0].clone(), quarter[2].clone()];
    let before = Against::PreviousPeriods.keys(&gap);
    assert_eq!(before[1].period.to_string(), "2025-12");
    assert_eq!(periods(Against::PreviousYear)[0], "actuals 2025-01");
    assert_eq!(
        periods(Against::Version("budget".into()))[2],
        "budget 2026-03"
    );
    let april: Period = "2026-04".parse().unwrap();
    assert_eq!((april.fiscal_quarter(1), april.fiscal_quarter(4)), (2, 1));
    assert_eq!("2026-03".parse::<Period>().unwrap().fiscal_quarter(4), 4);
}

/// The same commands for each month from 2026-01 on.
fn months(m: Model, count: u32, commands: impl Fn() -> Vec<Command>) -> (Document, Vec<Run>) {
    let mut doc = document(m, vec![]);
    let start: Period = "2026-01".parse().unwrap();
    let all: Vec<Period> = (0..count as i32).map(|i| start.plus(i).unwrap()).collect();
    for month in &all {
        let moved = commands()
            .into_iter()
            .map(|c| in_month(c, *month))
            .collect();
        doc.apply(moved, "", "", None).unwrap();
    }
    let runs = all.iter().map(|m| run_of(&doc, *m)).collect();
    (doc, runs)
}

fn in_month(command: Command, month: Period) -> Command {
    match command {
        Command::AddBatch { batch } => {
            let mut batch = (*batch).clone();
            batch.period = month;
            batch.id = format!("{}-{month}", batch.id);
            batch.sha256 = batch.id.clone();
            Command::AddBatch {
                batch: std::sync::Arc::new(batch),
            }
        }
        Command::SetMetricValues {
            metric,
            version,
            values,
            replace,
            ..
        } => Command::SetMetricValues {
            metric,
            version,
            period: month,
            values,
            replace,
        },
        other => other,
    }
}

fn run_of(doc: &Document, period: Period) -> Run {
    run(doc.state(), &RunKey { period, ..key() }).unwrap()
}

/// One item split evenly over three applications.
fn thirds() -> Model {
    let mut m = model(&["items", "apps"]);
    add(&mut m, "items", &["all"]);
    add(&mut m, "apps", &["a", "b", "c"]);
    let all = Placement::Object("all".into());
    m.assignment_rules = vec![place("x", Condition::default(), all)];
    m.allocation_rules = vec![rule("r", "items", &["all"], by("users"))];
    m
}

fn third_each() -> Vec<Command> {
    let users = [("a", None, "1"), ("b", None, "1"), ("c", None, "1")];
    vec![batch("j", &[("100", "x", "")]), values("users", &users)]
}

#[test]
fn rounding_does_not_drift_along_a_row() {
    let (_, runs) = months(thirds(), 12, third_each);
    let runs: Vec<&Run> = runs.iter().collect();
    let mut q = Analysis::new("apps", vec![axis("object")]);
    q.columns = Some(axis("period"));
    let p = ask(&runs, &q).deliver(2);
    assert_eq!(p.total(), d("1200"));
    for row in &p.rows {
        assert!((row.total() - d("400")).abs() <= d("0.01"), "{row:?}");
    }
}

#[test]
fn a_closed_month_without_the_tier_stopped_nothing_before_it() {
    let (mut doc, _) = months(thirds(), 1, third_each);
    let (january, february) = (
        key().period.plus(-2).unwrap(),
        key().period.plus(-1).unwrap(),
    );
    let shares = Method::Shares(portions(&[("tower", "100")]));
    let mut commands = vec![
        Command::ClosePeriod {
            version: "actuals".into(),
            period: january,
        },
        Command::PutTier {
            tier: Tier {
                id: "towers".into(),
                name: "Towers".into(),
            },
            position: Some(1),
        },
        Command::PutObject {
            object: object("tower", "towers"),
        },
        Command::PutAllocationRule {
            rule: rule("r", "items", &["all"], shares),
            position: None,
        },
        Command::PutAllocationRule {
            rule: rule("s", "towers", &["tower"], by("users")),
            position: None,
        },
    ];
    commands.extend(third_each().into_iter().map(|c| in_month(c, february)));
    doc.apply(commands, "", "", None).unwrap();
    let runs = [run_of(&doc, january), run_of(&doc, february)];
    let mut q = Analysis::new("apps", vec![axis("through:towers")]);
    q.columns = Some(axis("period"));
    assert_eq!(
        shown(&ask(&[&runs[0], &runs[1]], &q)),
        ["0 tower: 0 100", "0 Periods without this tier: 100 0"]
    );
}

#[test]
fn a_site_is_one_however_it_is_written() {
    let mut m = thirds();
    for (id, site) in [("a", "Milan"), ("b", "milan "), ("c", "Rome")] {
        let dimensions = &mut m.objects.get_mut(id).unwrap().dimensions;
        dimensions.insert("site".into(), site.into());
    }
    let (_, runs) = months(m, 1, || {
        let users = [("a", None, "1"), ("b", None, "1"), ("c", None, "2")];
        vec![batch("j", &[("100", "x", "")]), values("users", &users)]
    });
    let mut q = Analysis::new("apps", vec![axis("attribute:site")]);
    assert_eq!(shown(&ask(&[&runs[0]], &q)), ["0 Milan: 50", "0 Rome: 50"]);
    q.filters = vec![Filter {
        axis: axis("attribute:site"),
        keys: vec![Key::Value("MILAN".into())],
        except: false,
    }];
    assert_eq!(shown(&ask(&[&runs[0]], &q)), ["0 Milan: 50"]);
}

#[test]
fn a_question_that_would_mislead_is_refused() {
    let (doc, runs) = months(thirds(), 2, third_each);
    let mut report = Report {
        id: "r".into(),
        name: "r".into(),
        note: String::new(),
        analysis: Analysis::new("apps", vec![axis("period")]),
        against: Some(Against::PreviousPeriods),
        chart: Chart::Auto,
        show: Show::Amounts,
    };
    let refused = |report: &Report| {
        let put = Command::PutReport {
            report: report.clone(),
            position: None,
        };
        let mut doc = doc.clone();
        assert!(doc.apply(vec![put], "", "", None).is_err());
        report
            .answer(doc.state(), &[&runs[1]], &[&runs[0]])
            .is_err()
    };
    // No month has a row on both sides.
    assert!(refused(&report));
    // A filter emptied by who may not see its values would let everything in.
    report.against = None;
    report.analysis.filters = vec![Filter {
        axis: axis("dimension:tag"),
        keys: vec![],
        except: true,
    }];
    assert!(refused(&report));
    report.analysis.filters[0].keys = vec![Key::Value("nobody".into())];
    report.analysis.filters[0].except = false;
    let answer = report.answer(doc.state(), &[&runs[0]], &[]).unwrap();
    assert_eq!(answer.notes, ["No cost matches the filters."]);
}
