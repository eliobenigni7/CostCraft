//! One test for each suspicion raised by reading the engine against the documents.

mod common;

use std::cmp::Ordering;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use common::*;
use costcraft_core::*;

fn everything_to(id: &str) -> AssignmentRule {
    place(
        "all",
        Condition::default(),
        Placement::Object(id.to_string()),
    )
}

fn follow(dimension: &str) -> Method {
    Method::Follow {
        dimension: dimension.into(),
    }
}

fn peers(mut r: AllocationRule) -> AllocationRule {
    r.reach = Reach::Peers;
    r
}

fn traced(r: &Run, id: &str) -> Trace {
    trace(r, &TraceTarget::Object(id.into())).unwrap()
}

fn scenario(changes: Vec<Change>) -> Command {
    Command::PutScenario {
        scenario: Scenario {
            id: "s".into(),
            name: "S".into(),
            version: "actuals".into(),
            changes,
        },
    }
}

fn scenario_key() -> RunKey {
    RunKey {
        scenario: Some("s".into()),
        ..key()
    }
}

/// `R` holds the ledger and is divided by `users` over the applications.
fn small() -> Model {
    let mut m = model(&["pool", "app"]);
    add(&mut m, "pool", &["R"]);
    add(&mut m, "app", &["A", "B", "C"]);
    m.assignment_rules = vec![everything_to("R")];
    m.allocation_rules = vec![rule("users", "pool", &["R"], by("users"))];
    m
}

fn users() -> Command {
    values(
        "users",
        &[("A", None, "1"), ("B", None, "1"), ("C", None, "1")],
    )
}

// --- figures -------------------------------------------------------------------------------------

#[test]
fn a_fixed_amount_equal_to_the_balance_is_taken() {
    // 100 and 200 are both divided in three, so each of A, B and C holds exactly 100.
    let mut m = model(&["pool", "app", "unit"]);
    add(&mut m, "pool", &["P", "Q"]);
    add(&mut m, "app", &["A", "B", "C"]);
    add(&mut m, "unit", &["U"]);
    m.assignment_rules = vec![place(
        "tag",
        Condition::default(),
        Placement::Follow("tag".into()),
    )];
    m.allocation_rules = vec![rule("split", "pool", &["P", "Q"], by("users"))];
    for id in ["A", "B", "C"] {
        m.allocation_rules.push(rule(
            id,
            "app",
            &[id],
            Method::Amounts(portions(&[("U", "100")])),
        ));
    }
    let lines = batch("x", &[("100", "P", ""), ("200", "Q", "")]);
    let r = calculate(&document(m, vec![lines, users()]));
    assert_eq!(stopped(&r, Reason::AboveAvailable), Decimal::ZERO);
}

#[test]
fn a_fixed_amount_takes_the_same_part_whatever_the_order_of_imports() {
    let run_in = |order: [&str; 2]| {
        let mut m = small();
        m.allocation_rules = vec![
            rule(
                "fixed",
                "pool",
                &["R"],
                Method::Amounts(portions(&[("C", "0.000000000001")])),
            ),
            rule("tag", "pool", &["R"], follow("tag")),
        ];
        let lines = order
            .iter()
            .map(|tag| batch(tag, &[("1", tag, "")]))
            .collect();
        object_costs(&[&calculate(&document(m, lines))])
    };
    assert_eq!(run_in(["A", "B"]), run_in(["B", "A"]));
}

// --- loops ---------------------------------------------------------------------------------------

#[test]
fn objects_without_a_site_cannot_form_a_loop() {
    // Everyone charges the peers of the same site. X and Y have none yet: cost they hold may carry
    // a site and reach A, but nothing can match X or Y themselves.
    let mut m = model(&["app"]);
    add(&mut m, "app", &["A", "X", "Y"]);
    let a = m.objects.get_mut("A").unwrap();
    a.dimensions.insert("site".into(), "north".into());
    m.assignment_rules = vec![everything_to("X")];
    let mut r = peers(rule(
        "site",
        "app",
        &[],
        Method::Driver {
            metric: "users".into(),
            targets: Selection::All,
            matching: Some("site".into()),
        },
    ));
    r.sources = Selection::All;
    m.allocation_rules = vec![r];
    let same = [("A", None, "1"), ("X", None, "1"), ("Y", None, "1")];
    let doc = document(
        m,
        vec![batch("x", &[("10", "", "north")]), values("users", &same)],
    );
    assert_eq!(run(doc.state(), &key()).map(|r| cost(&r, "A")), Ok(d("10")));
}

#[test]
fn a_rule_that_charges_its_own_source_is_a_loop() {
    let mut m = model(&["app"]);
    add(&mut m, "app", &["A"]);
    m.allocation_rules = vec![peers(rule(
        "self",
        "app",
        &["A"],
        Method::Shares(portions(&[("A", "10")])),
    ))];
    let doc = document(m, vec![]);
    let e = run(doc.state(), &key()).unwrap_err();
    assert_eq!(e, Error::Loop(vec!["A".into(), "A".into()]));
}

// --- trace ---------------------------------------------------------------------------------------

#[test]
fn the_trace_of_a_parent_does_not_count_peers_twice() {
    let mut m = model(&["app"]);
    add(&mut m, "app", &["Group", "A", "B"]);
    for id in ["A", "B"] {
        m.objects.get_mut(id).unwrap().parent = Some("Group".into());
    }
    m.assignment_rules = vec![everything_to("A")];
    m.allocation_rules = vec![peers(rule(
        "peer",
        "app",
        &["A"],
        Method::Shares(portions(&[("B", "100")])),
    ))];
    let r = calculate(&document(m, vec![batch("x", &[("100", "", "")])]));
    let group = &tier_table(&[&r], "app")[0];
    assert_eq!((group.id.as_str(), group.cost.net()), ("Group", d("100")));
    let t = traced(&r, "Group");
    assert_eq!(t.amount, d("100"), "one line of 100 cannot explain more");
    assert!(t.lines.iter().all(|l| l.share <= d("100")));
}

// --- closed periods and reports ------------------------------------------------------------------

/// `m` with one line of 100 in March, closed, and the same in April.
fn two_months(m: Model) -> (Document, RunKey) {
    let april = period().next();
    let Command::AddBatch { batch: march } = batch("mar", &[("100", "", "")]) else {
        unreachable!()
    };
    let mut second = (*march).clone();
    second.id = "apr".into();
    second.period = april;
    let doc = document(
        m,
        vec![
            Command::AddBatch { batch: march },
            Command::AddBatch {
                batch: Arc::new(second),
            },
            Command::ClosePeriod {
                version: "actuals".into(),
                period: period(),
            },
        ],
    );
    let next = RunKey {
        period: april,
        ..key()
    };
    (doc, next)
}

#[test]
fn an_object_that_changed_tier_is_counted_once_in_each() {
    let mut m = model(&["pool", "app"]);
    add(&mut m, "pool", &["R", "S"]);
    add(&mut m, "app", &["A"]);
    m.assignment_rules = vec![everything_to("R")];
    let (mut doc, april) = two_months(m);
    doc.apply(
        vec![
            Command::PutAssignmentRule {
                rule: everything_to("S"),
                position: None,
            },
            Command::PutObject {
                object: object("R", "app"),
            },
            Command::PutAllocationRule {
                rule: rule(
                    "move",
                    "pool",
                    &["S"],
                    Method::Shares(portions(&[("R", "100")])),
                ),
                position: None,
            },
        ],
        "test",
        "",
        None,
    )
    .unwrap();
    let (a, b) = (
        run(doc.state(), &key()).unwrap(),
        run(doc.state(), &april).unwrap(),
    );
    let runs = [&a, &b];
    for row in reconciliation(&runs).iter().skip(1) {
        let table = tier_table(&runs, row.tier.as_deref().unwrap());
        let sum: Decimal = table.iter().map(|o| o.cost.arrived).sum();
        assert_eq!(sum, row.arrived, "objects of tier {}", row.name);
    }
}

/// The rows of every tier add up to the ledger total of the runs.
fn every_tier_adds_up(runs: &[&Run]) {
    let total = ledger_total(runs);
    for row in reconciliation(runs).iter().skip(1) {
        let sum = row.arrived + row.unallocated_before + row.without_tier;
        assert_eq!(sum, total, "tier {}", row.name);
    }
}

#[test]
fn months_with_different_tiers_reconcile_and_compare() {
    let mut m = model(&["pool", "app"]);
    add(&mut m, "pool", &["R"]);
    add(&mut m, "app", &["A"]);
    m.assignment_rules = vec![everything_to("R")];
    let all = |to: &str| Method::Shares(portions(&[(to, "100")]));
    m.allocation_rules = vec![rule("old", "pool", &["R"], all("A"))];
    let (mut doc, april) = two_months(m);
    let put = |rule| Command::PutAllocationRule {
        rule,
        position: None,
    };
    let change = vec![
        Command::RemoveAllocationRule { id: "old".into() },
        Command::PutTier {
            tier: Tier {
                id: "mid".into(),
                name: "mid".into(),
            },
            position: Some(1),
        },
        Command::PutObject {
            object: object("M", "mid"),
        },
        put(rule("new", "pool", &["R"], all("M"))),
        put(rule("newer", "mid", &["M"], all("A"))),
    ];
    doc.apply(change, "test", "", None).unwrap();
    let march = run(doc.state(), &key()).unwrap();
    let april = run(doc.state(), &april).unwrap();
    every_tier_adds_up(&[&march, &april]);
    let moved: Vec<(String, Decimal)> = rule_table(&[&march, &april])
        .into_iter()
        .map(|r| (r.id, r.moved))
        .collect();
    assert_eq!(
        moved,
        ["new", "newer", "old"].map(|id| (id.to_string(), d("100")))
    );
    for (a, b) in [(&march, &april), (&april, &march)] {
        let rows = compare(&[a], &[b]);
        for tier in ["pool", "mid", "app"] {
            let here = rows.iter().filter(|r| r.tier == tier);
            let sums = here.fold((Decimal::ZERO, Decimal::ZERO), |s, r| {
                (s.0 + r.a, s.1 + r.b)
            });
            assert_eq!(sums, (d("100"), d("100")), "{tier}");
        }
    }
}

#[test]
fn the_trace_of_a_group_over_months_matches_its_table() {
    let mut m = model(&["pool"]);
    add(&mut m, "pool", &["P1", "P2", "Z1", "Z2"]);
    let mut x = object("X", "pool");
    x.parent = Some("P1".into());
    m.objects.insert("X".into(), x.clone());
    m.assignment_rules = vec![everything_to("X")];
    // P1 and P2 stay parents whichever holds X.
    for (child, parent) in [("Z1", "P1"), ("Z2", "P2")] {
        m.objects.get_mut(child).unwrap().parent = Some(parent.into());
    }
    let (mut doc, april) = two_months(m);
    x.parent = Some("P2".into());
    doc.apply(vec![Command::PutObject { object: x }], "test", "", None)
        .unwrap();
    let march = run(doc.state(), &key()).unwrap();
    let april = run(doc.state(), &april).unwrap();
    let runs = [&march, &april];
    for row in tier_table(&runs, "pool") {
        let found = trace_all(&runs, &TraceTarget::Object(row.id.clone())).unwrap();
        let sum: Decimal = found.iter().map(|(_, t)| t.amount).sum();
        assert_eq!(sum, row.cost.net(), "{}", row.id);
    }
}

#[test]
fn groups_nest_only_so_deep() {
    let mut m = model(&["pool"]);
    let mut above = None;
    for i in 0..40 {
        let mut o = object(&format!("L{i}"), "pool");
        o.parent = above.replace(o.id.clone());
        m.objects.insert(o.id.clone(), o);
    }
    assert!(m.problems().iter().any(|p| p.contains("levels down")));
    m.objects
        .retain(|_, o| o.id[1..].parse::<u32>().unwrap() <= 32);
    assert_eq!(m.problems(), Vec::<String>::new());

    let category = |id: &str, parent: &str| Category {
        id: id.into(),
        name: id.into(),
        parent: Some(parent.into()),
    };
    m.taxonomies[0].categories = vec![category("x", "y"), category("y", "x")];
    assert!(m.problems().iter().any(|p| p.contains("under itself")));
}

#[test]
fn a_comparison_adds_up_when_a_scenario_moves_an_object() {
    let mut m = model(&["pool", "app"]);
    add(&mut m, "pool", &["R", "S"]);
    add(&mut m, "app", &["A"]);
    m.assignment_rules = vec![everything_to("R")];
    let changes = [
        Command::PutAssignmentRule {
            rule: everything_to("S"),
            position: None,
        },
        Command::PutObject {
            object: object("R", "app"),
        },
    ];
    let doc = document(
        m,
        vec![
            batch("x", &[("100", "", "")]),
            scenario(changes.into_iter().map(Change::Command).collect()),
        ],
    );
    let a = run(doc.state(), &key()).unwrap();
    let b = run(doc.state(), &scenario_key()).unwrap();
    let rows = compare(&[&a], &[&b]);
    for tier in ["pool", "app"] {
        let here = rows.iter().filter(|r| r.tier == tier);
        let sums = here.fold((Decimal::ZERO, Decimal::ZERO), |s, r| {
            (s.0 + r.a, s.1 + r.b)
        });
        assert_eq!(sums, (d("100"), d("100")), "{tier}");
    }
}

#[test]
fn figures_in_two_currencies_are_not_added() {
    let (mut doc, april) = two_months(small());
    let mut settings = doc.state().model.settings.clone();
    settings.currency = "USD".into();
    let changed = doc.apply(
        vec![
            Command::SetSettings { settings },
            Command::SetRate {
                version: "actuals".into(),
                period: april.period,
                currency: "EUR".into(),
                rate: Some(d("2")),
            },
        ],
        "test",
        "",
        None,
    );
    if changed.is_ok() {
        let (a, b) = (
            run(doc.state(), &key()).unwrap(),
            run(doc.state(), &april).unwrap(),
        );
        // 100 EUR and 200 USD. No report type can say so, and the total has no currency.
        assert_ne!(ledger_total(&[&a, &b]), d("300"));
    }
}

#[test]
fn a_rate_does_not_survive_a_change_of_reporting_currency() {
    // 1 GBP = 1.2 EUR. With USD as the reporting currency that number means nothing.
    let mut doc = document(
        small(),
        vec![Command::SetRate {
            version: "actuals".into(),
            period: period(),
            currency: "GBP".into(),
            rate: Some(d("1.2")),
        }],
    );
    let mut settings = doc.state().model.settings.clone();
    settings.currency = "USD".into();
    let changed = doc.apply(vec![Command::SetSettings { settings }], "test", "", None);
    assert!(changed.is_err() || doc.state().rates.is_empty());
}

#[test]
fn a_broken_closing_is_refused_when_the_file_is_opened() {
    let (doc, _) = two_months(small());
    let mut state = doc.state().clone();
    for closing in state.closings.values_mut() {
        Arc::make_mut(&mut closing.model).assignment_rules = vec![everything_to("nobody")];
    }
    if let Ok(doc) = Document::restore(state, vec![], 1) {
        let result = catch_unwind(AssertUnwindSafe(|| run(doc.state(), &key()).is_err()));
        assert!(result.is_ok(), "the run panicked");
    }
}

/// No accepted change moves a figure of a closed period, and undo brings back the same state.
#[test]
fn nothing_moves_a_closed_period() {
    let mut m = small();
    m.dimensions.push(Dimension {
        id: "team".into(),
        name: "Team".into(),
    });
    let mut doc = document(
        m,
        vec![
            batch("x", &[("100", "A", "north"), ("-7.77", "", "")]),
            users(),
            Command::ClosePeriod {
                version: "actuals".into(),
                period: period(),
            },
        ],
    );
    let figures = |doc: &Document| {
        let r = calculate(doc);
        (object_costs(&[&r]), unallocated_table(&[&r]))
    };
    let before = figures(&doc);
    let mut settings = doc.state().model.settings.clone();
    settings.currency = "USD".into();
    let id = || "users".to_string();
    let accepted = [
        Command::RemoveAllocationRule { id: id() },
        Command::RemoveMetric { id: id() },
        Command::RemoveAssignmentRule { id: "all".into() },
        Command::RemoveObject { id: "R".into() },
        Command::RemoveObject { id: "A".into() },
        Command::PutObject {
            object: object("B", "pool"),
        },
        Command::RemoveDimension { id: "tag".into() },
        Command::PutTier {
            tier: Tier {
                id: "new".into(),
                name: "New".into(),
            },
            position: Some(0),
        },
    ];
    for command in accepted {
        let what = command.describe();
        let state = doc.state().clone();
        doc.apply(vec![command], "test", "", None)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(figures(&doc), before, "{what}");
        let after = doc.state().clone();
        assert!(doc.undo("test", "") && *doc.state() == state, "{what}");
        assert!(doc.redo("test", "") && *doc.state() == after, "{what}");
    }
    let closed = || ("actuals".to_string(), period());
    let refused = [
        Command::SetSettings { settings },
        users(),
        batch("y", &[("1", "", "")]),
        Command::RemoveBatch { id: "x".into() },
        Command::RemoveVersion {
            id: "actuals".into(),
        },
        Command::SetRate {
            version: closed().0,
            period: closed().1,
            currency: "USD".into(),
            rate: Some(d("2")),
        },
        Command::ClosePeriod {
            version: closed().0,
            period: closed().1,
        },
    ];
    for command in refused {
        let what = command.describe();
        assert!(
            doc.apply(vec![command], "test", "", None).is_err(),
            "{what}"
        );
    }
    assert_eq!(figures(&doc), before);
}

// --- scenarios -----------------------------------------------------------------------------------

/// True if the change is refused when saved or when run.
fn refuses(change: Change) -> bool {
    let mut doc = document(small(), vec![batch("x", &[("100", "", "")]), users()]);
    doc.apply(vec![scenario(vec![change])], "test", "", None)
        .is_err()
        || run(doc.state(), &scenario_key()).is_err()
}

#[test]
fn a_scenario_cannot_set_a_rate_of_zero() {
    for rate in ["0", "-1"] {
        assert!(
            refuses(Change::Command(Command::SetRate {
                version: "actuals".into(),
                period: period(),
                currency: "USD".into(),
                rate: Some(d(rate)),
            })),
            "{rate}"
        );
    }
}

#[test]
fn a_scenario_cannot_set_values_that_refer_to_nothing() {
    for (metric, object) in [("usres", "A"), ("users", "AA")] {
        assert!(
            refuses(Change::Command(values(metric, &[(object, None, "5")]))),
            "{metric} of {object}"
        );
    }
}

#[test]
fn a_scenario_cannot_scale_by_an_unknown_dimension() {
    let clause = Clause {
        dimension: "vendro".into(),
        test: Test::NotIn(vec!["acme".into()]),
    };
    assert!(refuses(Change::ScaleLedger {
        when: Condition(vec![clause]),
        percent: d("10"),
    }));
}

// --- values --------------------------------------------------------------------------------------

#[test]
fn every_value_that_is_accepted_can_be_read_back() {
    if let Ok((value, _)) = Decimal::parse("1000000000000000.0000000000005") {
        assert_eq!(value.to_string().parse(), Ok(value));
    }
}

#[test]
fn an_empty_value_only_passes_empty_and_not_in() {
    assert!(!Test::Contains(String::new()).holds(""));
    assert!(!Test::StartsWith(" ".into()).holds(" "));
}

#[test]
fn a_line_without_a_currency_is_not_guessed() {
    let Command::AddBatch { batch } = batch("x", &[("100", "", "")]) else {
        unreachable!()
    };
    let mut batch = (*batch).clone();
    let mut currency = ColumnBuilder::default();
    currency.push("");
    batch.lines.currencies = currency.finish();
    let mut doc = Document::new(small());
    let add = Command::AddBatch {
        batch: Arc::new(batch),
    };
    assert!(doc.apply(vec![add], "test", "", None).is_err() || run(doc.state(), &key()).is_err());
}

// --- arithmetic at the extremes ------------------------------------------------------------------

/// Little-endian 32-bit digits, as simple as it gets.
fn product(a: u128, b: u128) -> [u32; 8] {
    let digit = |x: u128, i: usize| (x >> (32 * i)) as u32 as u64;
    let mut out = [0u32; 8];
    for i in 0..4 {
        let mut carry = 0u64;
        for j in 0..4 {
            carry += u64::from(out[i + j]) + digit(a, i) * digit(b, j);
            out[i + j] = carry as u32;
            carry >>= 32;
        }
        out[i + 4] = carry as u32;
    }
    out
}

fn sum(mut a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    let mut carry = 0u64;
    for (a, b) in a.iter_mut().zip(b) {
        carry += u64::from(*a) + u64::from(b);
        *a = carry as u32;
        carry >>= 32;
    }
    assert_eq!(carry, 0);
    a
}

fn order(a: [u32; 8], b: [u32; 8]) -> Ordering {
    a.iter().rev().cmp(b.iter().rev())
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Any number of bits up to `bits`, often all ones or a power of two.
    fn wide(&mut self, bits: u32) -> u128 {
        let size = (self.next() % u64::from(bits)) as u32 + 1;
        let full = u128::MAX >> (128 - size);
        match self.next() % 5 {
            0 => full,
            1 => 1 << (size - 1),
            _ => (u128::from(self.next()) << 64 | u128::from(self.next())) & full,
        }
    }
}

#[test]
fn apportion_is_the_largest_remainder_method_at_any_size() {
    let mut dice = Dice(7);
    let mut done = 0;
    for _ in 0..200_000 {
        let total = dice.wide(126);
        let n = 1 + dice.next() as usize % 6;
        let weights: Vec<u128> = (0..n)
            .map(|_| match dice.next() % 6 {
                0 => 0,
                _ => dice.wide(124),
            })
            .collect();
        let whole: u128 = weights.iter().sum();
        let as_decimals: Vec<Decimal> = weights
            .iter()
            .map(|w| Decimal::from_raw(*w as i128))
            .collect();
        let parts = apportion(Decimal::from_raw(total as i128), &as_decimals);
        let Some(parts) = parts else {
            assert_eq!(whole, 0);
            continue;
        };
        done += 1;
        let parts: Vec<u128> = parts.iter().map(|p| p.raw() as u128).collect();
        assert_eq!(parts.iter().sum::<u128>(), total);
        // Each part is the exact share rounded down or up: part·W ≤ T·w < (part + 1)·W, or one
        // more. The remainder T·w − floor·W decides who gets the units left over.
        let mut given = vec![];
        for (part, weight) in parts.iter().zip(&weights) {
            let exact = product(total, *weight);
            let up = order(product(*part, whole), exact) == Ordering::Greater;
            let floor = part - u128::from(up);
            assert!(order(product(floor, whole), exact) != Ordering::Greater);
            assert!(order(product(floor + 1, whole), exact) == Ordering::Greater);
            // −remainder + W, comparable without subtraction: larger means less deserving.
            given.push((up, floor, *weight));
        }
        for (i, a) in given.iter().enumerate().filter(|(_, a)| a.0) {
            for (j, b) in given.iter().enumerate().filter(|(_, b)| !b.0) {
                // rest(a) ≥ rest(b)  ⇔  T·wa + floor(b)·W ≥ T·wb + floor(a)·W; ties to the first.
                let left = sum(product(total, a.2), product(b.1, whole));
                let right = sum(product(total, b.2), product(a.1, whole));
                match order(left, right) {
                    Ordering::Greater => {}
                    Ordering::Equal => assert!(i < j),
                    Ordering::Less => panic!("{total} over {weights:?} gave {parts:?}"),
                }
            }
        }
        let mirror = apportion(Decimal::from_raw(-(total as i128)), &as_decimals).unwrap();
        assert!(
            mirror
                .iter()
                .zip(&parts)
                .all(|(a, b)| a.raw() == -(*b as i128))
        );
    }
    assert!(done > 190_000);
}

#[test]
fn mul_div_rounds_half_away_from_zero_at_any_size() {
    let mut dice = Dice(11);
    let mut fits = 0;
    for _ in 0..300_000 {
        let (a, b, c) = (dice.wide(127), dice.wide(127), dice.wide(127));
        let sign =
            |x: u128, odd: bool| Decimal::from_raw(if odd { -(x as i128) } else { x as i128 });
        let bits = dice.next();
        let (na, nb, nc) = (bits & 1 == 1, bits & 2 == 2, bits & 4 == 4);
        let found = sign(a, na).mul_div(sign(b, nb), sign(c, nc));
        let exact = product(a, b);
        match found {
            Some(q) => {
                fits += 1;
                assert!(q.is_zero() || q.is_negative() == (na ^ nb ^ nc));
                let q = q.raw().unsigned_abs();
                // (2q − 1)·c ≤ 2ab < (2q + 1)·c, in halves of c to stay within 256 bits.
                let twice = sum(exact, exact);
                let near = sum(product(q, c), product(q, c));
                let half = product(c, 1);
                assert!(order(twice, sum(near, half)) == Ordering::Less);
                assert!(order(sum(twice, half), near) != Ordering::Less);
            }
            // Refused only when the result really is too large.
            None => assert!(
                order(sum(exact, exact), {
                    let m = i128::MAX as u128;
                    sum(sum(product(m, c), product(m, c)), product(c, 1))
                }) != Ordering::Less
            ),
        }
    }
    assert!(fits > 100_000, "{fits}");
    assert_eq!(Decimal::ONE.mul_div(Decimal::ONE, Decimal::ZERO), None);
}

#[test]
fn delivered_figures_add_up_and_move_by_less_than_a_unit() {
    let mut dice = Dice(13);
    for _ in 0..100_000 {
        let n = dice.next() as usize % 9;
        let bits = [2, 34, 41, 80][dice.next() as usize % 4];
        let parts: Vec<Decimal> = (0..n)
            .map(|_| {
                let raw = dice.wide(bits) as i128;
                Decimal::from_raw(if dice.next().is_multiple_of(3) {
                    -raw
                } else {
                    raw
                })
            })
            .collect();
        for decimals in [0, 2, 6] {
            let unit = 10i128.pow(12 - u32::from(decimals));
            let (total, rounded) = deliver(&parts, decimals);
            assert_eq!(
                total,
                parts.iter().copied().sum::<Decimal>().round(decimals)
            );
            assert_eq!(rounded.iter().copied().sum::<Decimal>(), total);
            for (a, b) in parts.iter().zip(&rounded) {
                assert!((a.raw() - b.raw()).abs() < unit, "{parts:?}");
                assert_eq!(b.raw() % unit, 0);
            }
            let opposite: Vec<Decimal> = parts.iter().map(|p| -*p).collect();
            let (_, mirror) = deliver(&opposite, decimals);
            assert!(rounded.iter().zip(&mirror).all(|(a, b)| *a == -*b));
        }
    }
}

#[test]
fn a_delivered_tree_adds_up_at_every_level() {
    // A parent of three thirds beside another object.
    let rows = [
        (0, d("10")),
        (1, d("3.334")),
        (1, d("3.333")),
        (1, d("3.333")),
        (0, d("0.005")),
    ];
    let (total, parts) = deliver_tree(&rows, 2);
    assert_eq!(total, d("10.01"));
    assert_eq!(parts[0], parts[1] + parts[2] + parts[3]);
    assert_eq!(parts[0] + parts[4], total);
}

#[test]
fn the_largest_amounts_run_and_trace() {
    // The largest value that can be typed, many times, over the largest and smallest weights.
    let most = "1000000000000000";
    let lines = vec![(most, "", ""); 2000];
    let doc = document(
        small(),
        vec![
            batch("x", &lines),
            values(
                "users",
                &[
                    ("A", None, most),
                    ("B", None, "0.000000000001"),
                    ("C", None, "999999999999999.999999999999"),
                ],
            ),
        ],
    );
    let r = calculate(&doc);
    assert_eq!(r.ledger_total, d(most).times(d("2000")).unwrap());
    let over = document(
        small(),
        vec![
            batch("x", &[(most, "", "")]),
            scenario(vec![Change::ScaleLedger {
                when: Condition::default(),
                percent: d("10"),
            }]),
        ],
    );
    assert_eq!(
        run(over.state(), &scenario_key()).err(),
        Some(Error::Overflow)
    );
}

// --- behaviour found where the documents are silent, and a trap in time --------------------------

#[test]
fn reopening_after_an_object_was_removed_needs_its_values_dropped_in_the_same_change() {
    let mut doc = document(
        small(),
        vec![
            batch("x", &[("100", "", "")]),
            users(),
            Command::ClosePeriod {
                version: "actuals".into(),
                period: period(),
            },
            Command::RemoveObject { id: "C".into() },
        ],
    );
    let reopen = || Command::ReopenPeriod {
        version: "actuals".into(),
        period: period(),
    };
    assert!(doc.apply(vec![reopen()], "test", "", None).is_err());
    let left = values("users", &[("A", None, "1"), ("B", None, "1")]);
    doc.apply(vec![reopen(), left], "test", "", None).unwrap();
    assert_eq!(cost(&calculate(&doc), "A"), d("50"));
}

#[test]
fn many_warnings_in_the_last_tier_take_no_longer_than_many_stops() {
    let time = |tiers: &[&str]| {
        let mut m = model(tiers);
        add(&mut m, "app", &["A", "B"]);
        m.assignment_rules = vec![everything_to("A")];
        m.allocation_rules = vec![peers(rule(
            "peer",
            "app",
            &["A"],
            Method::Driver {
                metric: "users".into(),
                targets: Selection::All,
                matching: Some("tag".into()),
            },
        ))];
        let tags: Vec<String> = (0..40_000).map(|i| format!("invoice {i}")).collect();
        let lines: Vec<_> = tags.iter().map(|t| ("1", t.as_str(), "")).collect();
        let doc = document(
            m,
            vec![batch("x", &lines), values("users", &[("B", None, "1")])],
        );
        let at = std::time::Instant::now();
        run(doc.state(), &key()).unwrap();
        at.elapsed()
    };
    let (stops, warnings) = (time(&["app", "unit"]), time(&["app"]));
    assert!(warnings < 10 * stops, "{warnings:?} against {stops:?}");
}
