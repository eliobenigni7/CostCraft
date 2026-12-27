#![allow(dead_code)]
//! Short builders for synthetic models.

use std::collections::BTreeMap;
use std::sync::Arc;

use costcraft_core::*;

pub fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

pub fn period() -> Period {
    "2026-03".parse().unwrap()
}

pub fn key() -> RunKey {
    RunKey {
        version: "actuals".into(),
        period: period(),
        scenario: None,
    }
}

/// A model with the given tiers, and dimensions `tag` and `site`, metrics `users` and `hours`.
pub fn model(tiers: &[&str]) -> Model {
    let mut m = starter_model("Test", "EUR");
    m.tiers = tiers
        .iter()
        .map(|t| Tier {
            id: (*t).into(),
            name: (*t).into(),
        })
        .collect();
    m.dimensions = ["tag", "site"]
        .map(|x| Dimension {
            id: x.into(),
            name: x.into(),
        })
        .to_vec();
    m
}

pub fn object(id: &str, tier: &str) -> CostObject {
    CostObject {
        id: id.into(),
        name: id.into(),
        tier: tier.into(),
        ..Default::default()
    }
}

pub fn add(m: &mut Model, tier: &str, ids: &[&str]) {
    for id in ids {
        m.objects.insert((*id).into(), object(id, tier));
    }
}

pub fn place(id: &str, when: Condition, to: Placement) -> AssignmentRule {
    AssignmentRule {
        id: id.into(),
        name: id.into(),
        when,
        to,
        valid: Validity::default(),
    }
}

pub fn rule(id: &str, tier: &str, from: &[&str], method: Method) -> AllocationRule {
    AllocationRule {
        id: id.into(),
        name: id.into(),
        tier: tier.into(),
        sources: Selection::List(from.iter().map(|s| (*s).into()).collect()),
        reach: Reach::NextTier,
        method,
        valid: Validity::default(),
    }
}

pub fn by(metric: &str) -> Method {
    Method::Driver {
        metric: metric.into(),
        targets: Selection::All,
        matching: None,
    }
}

pub fn portions(list: &[(&str, &str)]) -> Vec<Portion> {
    list.iter()
        .map(|(o, v)| Portion {
            object: (*o).into(),
            value: d(v),
        })
        .collect()
}

/// Lines of `(amount, tag, site)`.
pub fn batch(id: &str, lines: &[(&str, &str, &str)]) -> Command {
    let mut tag = ColumnBuilder::default();
    let mut site = ColumnBuilder::default();
    let mut currency = ColumnBuilder::default();
    for (_, t, s) in lines {
        tag.push(t);
        site.push(s);
        currency.push("EUR");
    }
    Command::AddBatch {
        batch: Arc::new(Batch {
            id: id.into(),
            source: "test".into(),
            version: "actuals".into(),
            period: period(),
            file_name: format!("{id}.csv"),
            sha256: id.into(),
            imported_at: String::new(),
            author: String::new(),
            rejected: vec![],
            lines: Lines {
                rows: (0..lines.len() as u32).map(|i| i + 2).collect(),
                amounts: lines.iter().map(|(a, ..)| d(a)).collect(),
                currencies: currency.finish(),
                dimensions: BTreeMap::from([
                    ("tag".into(), tag.finish()),
                    ("site".into(), site.finish()),
                ]),
            },
        }),
    }
}

pub fn values(metric: &str, list: &[(&str, Option<&str>, &str)]) -> Command {
    Command::SetMetricValues {
        metric: metric.into(),
        version: "actuals".into(),
        period: period(),
        values: list
            .iter()
            .map(|(o, to, v)| MetricValue {
                object: (*o).into(),
                to: to.map(Into::into),
                value: Some(d(v)),
            })
            .collect(),
        replace: true,
    }
}

pub fn document(m: Model, commands: Vec<Command>) -> Document {
    let problems = m.problems();
    assert!(problems.is_empty(), "{problems:?}");
    let mut doc = Document::new(m);
    doc.apply(commands, "test", "", None).unwrap();
    doc
}

/// Runs and checks that the result reconciles and that every object traces to its lines.
pub fn calculate(doc: &Document) -> Run {
    let r = run(doc.state(), &key()).unwrap();
    assert_eq!(r.check(), Vec::<String>::new());
    for o in &r.objects {
        let t = trace(&r, &TraceTarget::Object(o.id.clone())).unwrap();
        assert_eq!(
            t.lines.iter().map(|l| l.share).sum::<Decimal>(),
            t.amount,
            "{}",
            o.id
        );
    }
    r
}

pub fn cost(r: &Run, id: &str) -> Decimal {
    object_costs(&[r])[id].net()
}

pub fn stopped(r: &Run, reason: Reason) -> Decimal {
    unallocated_table(&[r])
        .iter()
        .filter(|u| u.reason == reason)
        .map(|u| u.amount)
        .sum()
}
