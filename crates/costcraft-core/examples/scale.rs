//! Time and memory of one large month: `cargo run --release --example scale -- [key=value …]`.
//!
//! Keys: `lines`, `sites`, `tags` (share of tagged lines, in percent), `items`, `apps`, and
//! `carry=vendor`, which makes one more rule match on a dimension with `vendors` values.
//! `peers=N` lets N applications charge all others.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use costcraft_core::*;

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn units(n: usize) -> Decimal {
    Decimal::from_units(n as i64)
}

/// Peak working set in megabytes, asked of the system.
fn memory() -> String {
    let script = format!(
        "$p = Get-Process -Id {}; '{{0:N0}} MB now, {{1:N0}} MB peak' -f ($p.WorkingSet64 / 1MB), ($p.PeakWorkingSet64 / 1MB)",
        std::process::id()
    );
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_or("unknown".into(), |o| {
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        })
}

fn main() {
    let args: HashMap<String, String> = std::env::args()
        .skip(1)
        .filter_map(|a| a.split_once('=').map(|(k, v)| (k.into(), v.into())))
        .collect();
    let number = |key: &str, default: usize| {
        args.get(key)
            .map_or(default, |v| v.parse().expect("a number"))
    };
    let lines = number("lines", 500_000);
    let (items, towers, apps, business) = (number("items", 60), 40, number("apps", 250), 30);
    let (sites, tagged, vendors) = (
        number("sites", 12),
        number("tags", 60),
        number("vendors", 300),
    );
    let period: Period = "2026-03".parse().unwrap();
    let mut dice = Dice(42);

    let mut m = starter_model("Scale", "EUR");
    m.tiers = ["item", "tower", "app", "unit"]
        .map(|t| Tier {
            id: t.into(),
            name: t.into(),
        })
        .to_vec();
    m.dimensions = ["account", "application", "site", "vendor", "text"]
        .map(|x| Dimension {
            id: x.into(),
            name: x.into(),
        })
        .to_vec();
    m.metrics = [("servers", false), ("users", false), ("seats", true)]
        .map(|(id, pair)| Metric {
            id: id.into(),
            name: id.into(),
            unit: String::new(),
            pair,
        })
        .to_vec();
    m.objects.clear();
    for (tier, n) in [
        ("item", items),
        ("tower", towers),
        ("app", apps),
        ("unit", business),
    ] {
        for i in 0..n {
            let id = format!("{tier}-{i}");
            let mut dimensions = BTreeMap::new();
            if tier == "app" {
                dimensions.insert("site".into(), format!("site-{}", dice.below(sites)));
                dimensions.insert("vendor".into(), format!("vendor-{}", dice.below(vendors)));
            }
            let object = CostObject {
                name: format!("Name of {id}"),
                id: id.clone(),
                tier: tier.into(),
                dimensions,
                ..Default::default()
            };
            m.objects.insert(id, object);
        }
    }
    m.assignment_rules = vec![AssignmentRule {
        id: "account".into(),
        name: "By account".into(),
        when: Condition::default(),
        to: Placement::Follow("account".into()),
        valid: Validity::default(),
    }];
    let list = |tier: &str, from: usize, to: usize| {
        Selection::List((from..to).map(|i| format!("{tier}-{i}")).collect())
    };
    let driver = |metric: &str, matching: Option<&str>| Method::Driver {
        metric: metric.into(),
        targets: Selection::All,
        matching: matching.map(Into::into),
    };
    let mut rule = |id: &str, tier: &str, sources: Selection, method: Method| {
        m.allocation_rules.push(AllocationRule {
            id: id.into(),
            name: id.into(),
            tier: tier.into(),
            sources,
            reach: if id.starts_with("peer") {
                Reach::Peers
            } else {
                Reach::NextTier
            },
            method,
            valid: Validity::default(),
        });
    };
    // Half of the cost items belong to one tower each, the others are shared by all of them.
    for i in 0..items / 2 {
        let portion = Portion {
            object: format!("tower-{}", i % towers),
            value: Decimal::HUNDRED,
        };
        rule(
            &format!("direct-{i}"),
            "item",
            list("item", i, i + 1),
            Method::Shares(vec![portion]),
        );
    }
    rule("servers", "item", Selection::All, driver("servers", None));
    let follow = Method::Follow {
        dimension: "application".into(),
    };
    rule("tag", "tower", Selection::All, follow);
    if args.get("carry").is_some_and(|d| d == "vendor") {
        rule(
            "vendor",
            "tower",
            list("tower", 30, 40),
            driver("users", Some("vendor")),
        );
    }
    rule(
        "site",
        "tower",
        list("tower", 0, 15),
        driver("users", Some("site")),
    );
    rule("users", "tower", Selection::All, driver("users", None));
    let charging = number("peers", 1);
    for i in 0..charging {
        let method = Method::Driver {
            metric: "users".into(),
            targets: list("app", charging, apps),
            matching: None,
        };
        rule(&format!("peer-{i}"), "app", list("app", i, i + 1), method);
    }
    rule("seats", "app", Selection::All, driver("seats", None));

    let mut columns: Vec<(Id, ColumnBuilder)> = m
        .dimensions
        .iter()
        .map(|d| (d.id.clone(), ColumnBuilder::default()))
        .collect();
    let mut currencies = ColumnBuilder::default();
    let mut amounts = Vec::with_capacity(lines);
    for line in 0..lines {
        let raw = (1 + dice.below(500_000_000)) as i128 * 1_234_567;
        amounts.push(Decimal::from_raw(if dice.below(20) == 0 {
            -raw
        } else {
            raw
        }));
        currencies.push("EUR");
        for (id, column) in &mut columns {
            column.push(&match id.as_str() {
                "account" => format!("item-{}", dice.below(items)),
                "application" if dice.below(100) >= tagged => String::new(),
                "application" => format!("app-{}", dice.below(apps + apps / 50)),
                "site" => format!("site-{}", dice.below(sites)),
                "vendor" => format!("vendor-{}", dice.below(vendors)),
                _ => format!("invoice {}", line / 5),
            });
        }
    }
    let batch = Batch {
        id: "month".into(),
        source: "ledger".into(),
        version: "actuals".into(),
        period,
        file_name: "month.csv".into(),
        sha256: String::new(),
        imported_at: String::new(),
        author: String::new(),
        rejected: vec![],
        lines: Lines {
            rows: (0..lines as u32).collect(),
            amounts,
            currencies: currencies.finish(),
            dimensions: columns.into_iter().map(|(d, c)| (d, c.finish())).collect(),
        },
    };
    let mut set = |metric: &str, values: Vec<(String, Option<String>)>| Command::SetMetricValues {
        metric: metric.into(),
        version: "actuals".into(),
        period,
        values: values
            .into_iter()
            .map(|(object, to)| MetricValue {
                object,
                to,
                value: Some(units(1 + dice.below(400))),
            })
            .collect(),
        replace: true,
    };
    let all = |tier: &str, n: usize| (0..n).map(|i| format!("{tier}-{i}")).collect::<Vec<_>>();
    let mut seats = vec![];
    for (i, app) in all("app", apps).iter().enumerate() {
        for unit in 0..=i % 6 {
            let unit = format!("unit-{}", (i * 7 + unit * 5) % business);
            seats.push((app.clone(), Some(unit)));
        }
    }
    let alone = |ids: Vec<String>| ids.into_iter().map(|id| (id, None)).collect();
    let commands = vec![
        set("servers", alone(all("tower", towers))),
        set("users", alone(all("app", apps))),
        set("seats", seats),
        Command::AddBatch {
            batch: Arc::new(batch),
        },
    ];
    let mut doc = Document::new(m);
    let at = Instant::now();
    doc.apply(commands, "scale", "", None).unwrap();
    println!(
        "{lines} lines, {items} items, {towers} towers, {apps} applications, {business} units"
    );
    println!("apply and validate  {:?}, {}", at.elapsed(), memory());

    let key = RunKey {
        version: "actuals".into(),
        period,
        scenario: None,
    };
    let at = Instant::now();
    let r = run(doc.state(), &key).unwrap();
    println!("run                 {:?}, {}", at.elapsed(), memory());
    println!(
        "cells {}, flows {}, unallocated {}, warnings {}",
        r.cells.len(),
        r.flows.len(),
        r.unallocated.len(),
        r.warnings.len()
    );
    for (t, tier) in r.model.tiers.iter().enumerate() {
        let here = |cell: u32| r.tier_of(cell) == Some(t);
        println!(
            "  {:6} {} cells, {} moves out",
            tier.id,
            (0..r.cells.len() as u32).filter(|c| here(*c)).count(),
            r.flows.iter().filter(|f| here(f.from)).count()
        );
    }
    let at = Instant::now();
    let problems = r.check();
    println!(
        "check               {:?}, problems {problems:?}",
        at.elapsed()
    );
    let at = Instant::now();
    let costs = object_costs(&[&r]);
    reconciliation(&[&r]);
    unallocated_table(&[&r]);
    println!("tables              {:?}", at.elapsed());
    let (id, cost) = costs
        .iter()
        .filter(|(id, _)| id.starts_with("unit"))
        .max_by_key(|(_, c)| c.arrived)
        .unwrap();
    let at = Instant::now();
    let t = trace(&r, &TraceTarget::Object(id.clone())).unwrap();
    println!(
        "trace of {id}     {:?}: {} of {}, {} lines, {} steps",
        at.elapsed(),
        t.amount.to_fixed(2),
        cost.arrived.to_fixed(2),
        t.lines.len(),
        t.steps.len()
    );
    println!("memory              {}", memory());
}
