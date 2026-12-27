//! The behaviour settled in ADR 0001 to 0005, on synthetic figures.

mod common;

use common::*;
use costcraft_core::*;

fn everything_to(id: &str) -> AssignmentRule {
    place("all", Condition::default(), Placement::Object(id.into()))
}

/// Licences: 30,000 tagged CRM, 2,000 tagged CRM-old, 58,000 untagged.
fn licences() -> (Model, Vec<Command>) {
    let mut m = model(&["items", "apps"]);
    add(&mut m, "items", &["Licences"]);
    add(&mut m, "apps", &["CRM", "ERP", "HR", "BI"]);
    m.assignment_rules = vec![everything_to("Licences")];
    m.allocation_rules = vec![
        rule(
            "tagged",
            "items",
            &["Licences"],
            Method::Follow {
                dimension: "tag".into(),
            },
        ),
        rule("by users", "items", &["Licences"], by("users")),
    ];
    let commands = vec![
        batch(
            "b",
            &[
                ("30000", " crm ", ""),
                ("2000", "CRM-old", ""),
                ("58000", "", ""),
            ],
        ),
        values(
            "users",
            &[
                ("CRM", None, "300"),
                ("ERP", None, "200"),
                ("HR", None, "80"),
            ],
        ),
    ];
    (m, commands)
}

#[test]
fn worked_example_of_issue_8() {
    let (m, commands) = licences();
    let mut doc = document(m, commands);
    let r = calculate(&doc);
    assert_eq!(cost(&r, "CRM"), d("60000"));
    assert_eq!(cost(&r, "ERP"), d("20000"));
    assert_eq!(cost(&r, "HR"), d("8000"));
    assert_eq!(cost(&r, "BI"), d("0"));
    assert_eq!(stopped(&r, Reason::UnknownValue), d("2000"));
    assert_eq!(r.warnings.len(), 1);
    assert_eq!(r.object_name(r.warnings[0].missing[0]), "BI");

    let t = trace(&r, &TraceTarget::Object("CRM".into())).unwrap();
    let shares: Vec<_> = t.lines.iter().map(|l| (l.line, l.share)).collect();
    assert_eq!(shares, [(0, d("30000")), (2, d("30000"))]);

    // An alias is all it takes to settle the unknown value.
    let mut crm = doc.state().model.objects["CRM"].clone();
    crm.aliases.push("CRM-old".into());
    doc.apply(vec![Command::PutObject { object: crm }], "test", "", None)
        .unwrap();
    assert_eq!(cost(&calculate(&doc), "CRM"), d("62000"));
    assert!(doc.undo("test", ""));
    assert_eq!(cost(&calculate(&doc), "CRM"), d("60000"));
}

#[test]
fn a_rule_never_guesses() {
    let split = |method: Method, users: &[(&str, Option<&str>, &str)], amount: &str| {
        let mut m = model(&["items", "apps"]);
        add(&mut m, "items", &["Cloud"]);
        add(&mut m, "apps", &["A", "B"]);
        m.assignment_rules = vec![everything_to("Cloud")];
        m.allocation_rules = vec![
            rule("first", "items", &["Cloud"], method),
            rule(
                "fallback",
                "items",
                &["Cloud"],
                Method::Shares(portions(&[("B", "100")])),
            ),
        ];
        calculate(&document(
            m,
            vec![batch("b", &[(amount, "", "")]), values("users", users)],
        ))
    };
    let zero = split(by("users"), &[("A", None, "0")], "100");
    assert_eq!(stopped(&zero, Reason::MissingDriver), d("100"));
    let negative = split(by("users"), &[("A", None, "60"), ("B", None, "-50")], "100");
    assert_eq!(stopped(&negative, Reason::NegativeDriver), d("100"));

    let over = split(
        Method::Shares(portions(&[("A", "60"), ("B", "41")])),
        &[],
        "100",
    );
    assert_eq!(stopped(&over, Reason::AboveAvailable), d("100"));
    let under = split(Method::Shares(portions(&[("A", "60")])), &[], "100");
    assert_eq!((cost(&under, "A"), cost(&under, "B")), (d("60"), d("40")));

    let fixed = |wanted: &str, amount: &str| {
        split(Method::Amounts(portions(&[("A", wanted)])), &[], amount)
    };
    assert_eq!(cost(&fixed("30", "100"), "A"), d("30"));
    assert_eq!(cost(&fixed("30", "100"), "B"), d("70"));
    assert_eq!(
        stopped(&fixed("101", "100"), Reason::AboveAvailable),
        d("100")
    );
    assert_eq!(
        stopped(&fixed("30", "-100"), Reason::AboveAvailable),
        d("-100")
    );

    let held = split(Method::Hold { percent: d("25") }, &[], "100");
    assert_eq!(
        (stopped(&held, Reason::HeldBack), cost(&held, "B")),
        (d("25"), d("75"))
    );
}

#[test]
fn matching_keeps_cost_on_its_site() {
    let mut m = model(&["servers", "apps"]);
    add(&mut m, "servers", &["Rome", "Milan", "Shared"]);
    add(&mut m, "apps", &["A", "B", "C"]);
    for (id, site) in [
        ("Rome", "RM"),
        ("Milan", "MI"),
        ("A", "RM"),
        ("B", "RM"),
        ("C", "TO"),
    ] {
        m.objects
            .get_mut(id)
            .unwrap()
            .dimensions
            .insert("site".into(), site.into());
    }
    m.assignment_rules = vec![place(
        "tag",
        Condition::default(),
        Placement::Follow("tag".into()),
    )];
    let mut local = rule(
        "local",
        "servers",
        &["Rome", "Milan", "Shared"],
        by("users"),
    );
    local.method = Method::Driver {
        metric: "users".into(),
        targets: Selection::All,
        matching: Some("site".into()),
    };
    m.allocation_rules = vec![local];
    let doc = document(
        m,
        vec![
            batch(
                "b",
                &[
                    ("90", "Rome", ""),
                    ("50", "Milan", ""),
                    ("7", "Shared", "to"),
                ],
            ),
            values(
                "users",
                &[("A", None, "2"), ("B", None, "1"), ("C", None, "5")],
            ),
        ],
    );
    let r = calculate(&doc);
    assert_eq!(
        ["A", "B", "C"].map(|a| cost(&r, a)),
        [d("60"), d("30"), d("7")]
    );
    assert_eq!(stopped(&r, Reason::NoTarget), d("50"));
}

#[test]
fn peers_are_ordered_and_loops_refused() {
    let mut m = model(&["apps", "units"]);
    add(&mut m, "apps", &["A-crm", "B-erp", "Z-hub"]);
    add(&mut m, "units", &["Sales"]);
    m.assignment_rules = vec![place(
        "tag",
        Condition::default(),
        Placement::Follow("tag".into()),
    )];
    let mut hub = rule("hub", "apps", &["Z-hub"], by("users"));
    hub.reach = Reach::Peers;
    let on = |ids: &[&str]| {
        rule(
            "on",
            "apps",
            ids,
            Method::Shares(portions(&[("Sales", "100")])),
        )
    };
    m.allocation_rules = vec![hub, on(&["A-crm", "B-erp", "Z-hub"])];
    let lines = batch(
        "b",
        &[
            ("100", "A-crm", ""),
            ("200", "B-erp", ""),
            ("60", "Z-hub", ""),
        ],
    );
    let users = values(
        "users",
        &[
            ("A-crm", None, "2"),
            ("B-erp", None, "1"),
            ("Z-hub", None, "9"),
        ],
    );
    let mut doc = document(m, vec![lines, users]);
    let r = calculate(&doc);
    assert_eq!((cost(&r, "A-crm"), cost(&r, "B-erp")), (d("140"), d("220")));
    assert_eq!((cost(&r, "Z-hub"), cost(&r, "Sales")), (d("0"), d("360")));
    let rows = reconciliation(&[&r]);
    assert!(
        rows.iter()
            .all(|t| t.arrived + t.unallocated_before == d("360"))
    );

    let mut back = rule(
        "back",
        "apps",
        &["A-crm"],
        Method::Shares(portions(&[("Z-hub", "10")])),
    );
    back.reach = Reach::Peers;
    doc.apply(
        vec![Command::PutAllocationRule {
            rule: back,
            position: Some(0),
        }],
        "t",
        "",
        None,
    )
    .unwrap();
    let Err(Error::Loop(path)) = run(doc.state(), &key()) else {
        panic!("a loop must be refused")
    };
    assert_eq!(path.first(), path.last());
    assert_eq!(path.len(), 3);
}

#[test]
fn a_credit_note_cancels_its_invoice() {
    let (mut m, mut commands) = licences();
    m.allocation_rules.insert(
        0,
        rule(
            "fixed",
            "items",
            &["Licences"],
            Method::Amounts(portions(&[("HR", "0")])),
        ),
    );
    commands[0] = batch(
        "b",
        &[
            ("100.01", "", ""),
            ("-100.01", "", ""),
            ("0.07", "CRM", ""),
            ("-0.07", "CRM", ""),
        ],
    );
    let r = calculate(&document(m, commands));
    assert!(
        ["CRM", "ERP", "HR"]
            .iter()
            .all(|a| cost(&r, a) == Decimal::ZERO)
    );
    let apps = &reconciliation(&[&r])[2];
    assert_eq!((apps.charges, apps.credits), (d("100.08"), d("-100.08")));
}

#[test]
fn closing_freezes_the_model_and_the_data() {
    let (m, commands) = licences();
    let mut doc = document(m, commands);
    let close = Command::ClosePeriod {
        version: "actuals".into(),
        period: period(),
    };
    doc.apply(vec![close], "test", "", None).unwrap();
    doc.apply(
        vec![Command::RemoveAllocationRule {
            id: "by users".into(),
        }],
        "test",
        "",
        None,
    )
    .unwrap();
    assert_eq!(cost(&calculate(&doc), "CRM"), d("60000"));
    let refused = doc.apply(vec![batch("late", &[("1", "", "")])], "test", "", None);
    assert!(matches!(refused, Err(Error::Invalid(_))));
    let reopen = Command::ReopenPeriod {
        version: "actuals".into(),
        period: period(),
    };
    doc.apply(vec![reopen], "test", "", None).unwrap();
    assert_eq!(cost(&calculate(&doc), "CRM"), d("30000"));
}

#[test]
fn a_scenario_changes_nothing_but_its_own_run() {
    let (m, commands) = licences();
    let mut doc = document(m, commands);
    let tagged = Condition(vec![Clause {
        dimension: "tag".into(),
        test: Test::Empty,
    }]);
    let scenario = Scenario {
        id: "cut".into(),
        name: "Cut".into(),
        version: "actuals".into(),
        changes: vec![
            Change::ScaleLedger {
                when: tagged,
                percent: d("-50"),
            },
            Change::Command(values("users", &[("CRM", None, "1")])),
        ],
    };
    doc.apply(vec![Command::PutScenario { scenario }], "test", "", None)
        .unwrap();
    let what_if = run(
        doc.state(),
        &RunKey {
            scenario: Some("cut".into()),
            ..key()
        },
    )
    .unwrap();
    assert_eq!(what_if.check(), Vec::<String>::new());
    assert_eq!(
        (what_if.ledger_total, cost(&what_if, "CRM")),
        (d("61000"), d("59000"))
    );
    let base = calculate(&doc);
    let rows = compare(&[&base], &[&what_if]);
    let crm = rows
        .iter()
        .find(|r| r.object.as_deref() == Some("CRM"))
        .unwrap();
    assert_eq!(crm.delta(), d("-1000"));
}

#[test]
fn a_change_is_applied_whole_or_not_at_all() {
    let (m, commands) = licences();
    let mut doc = document(m, commands);
    let before = doc.state().clone();
    let revision = doc.revision();
    let bad = vec![
        Command::PutObject {
            object: object("New", "apps"),
        },
        Command::RemoveObject {
            id: "Licences".into(),
        },
    ];
    let Err(Error::Invalid(problems)) = doc.apply(bad, "test", "", None) else {
        panic!()
    };
    assert!(
        problems.iter().any(|p| p.contains("Licences")),
        "{problems:?}"
    );
    assert_eq!((doc.state(), doc.revision()), (&before, revision));
    let new = vec![Command::PutObject {
        object: object("New", "apps"),
    }];
    let stale = doc.apply(new.clone(), "test", "", Some(revision + 1));
    assert!(matches!(stale, Err(Error::Conflict { .. })));
    let outcome = doc.apply(new, "test", "", Some(revision)).unwrap();
    assert_eq!(
        outcome.notices,
        ["\"New\" joins rule \"by users\" as a target"]
    );
}

#[test]
fn commands_survive_json() {
    let (m, _) = licences();
    let list: Vec<Command> = m
        .allocation_rules
        .into_iter()
        .map(|rule| Command::PutAllocationRule {
            rule,
            position: None,
        })
        .chain([values("users", &[("A", Some("B"), "1.5")])])
        .collect();
    let text = serde_json::to_string(&list).unwrap();
    assert_eq!(serde_json::from_str::<Vec<Command>>(&text).unwrap(), list);

    // A misspelt field must not be lost in silence.
    let typo = r#"{"command":"remove_tier","id":"apps","postion":3}"#;
    assert!(serde_json::from_str::<Command>(typo).is_err());
}
