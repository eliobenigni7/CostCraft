//! From a figure back to the ledger lines behind it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::engine::{Place, Reason, RuleRef, Run};
use crate::{Decimal, Error, Id, apportion};

/// The figure to explain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceTarget {
    /// The net cost of an object after peer allocations, or of the objects below a parent.
    Object(Id),
    /// What came to them from the previous tier or the ledger, before peer allocations.
    Arrived(Id),
    /// What one object passed to another.
    Move { from: Id, to: Id },
    /// Cost that stopped; `object` is absent at the ledger, other absent fields match anything.
    Unallocated {
        #[serde(default)]
        object: Option<Id>,
        reason: Reason,
        #[serde(default)]
        rule: Option<Id>,
        #[serde(default)]
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Trace {
    pub amount: Decimal,
    /// The moves that brought the figure here, nearest first.
    pub steps: Vec<TraceStep>,
    /// The part of each ledger line in the figure. They add up to `amount`.
    pub lines: Vec<LineShare>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceStep {
    pub from: u32,
    pub to: u32,
    pub rule: RuleRef,
    pub amount: Decimal,
    pub weight: Decimal,
    pub weight_total: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineShare {
    /// Index in [`Run::batches`].
    pub batch: u32,
    pub line: u32,
    pub share: Decimal,
}

/// Explains a figure of several runs added together, with the position of each run it touches.
///
/// Groups are those of the newest model that has the object, as in [`crate::tier_table`], and an
/// object that changed tier is explained in its newest one.
pub fn trace_all(runs: &[&Run], target: &TraceTarget) -> Result<Vec<(usize, Trace)>, Error> {
    let scope = match target {
        TraceTarget::Object(id) | TraceTarget::Arrived(id) => {
            let (model, object) = runs
                .iter()
                .rev()
                .find_map(|r| r.model.objects.get(id).map(|o| (&r.model, o)))
                .ok_or_else(|| Error::NotFound(format!("cost object \"{id}\"")))?;
            let below = model.select(&object.tier, &crate::Selection::Under(id.clone()));
            let mut ids: BTreeSet<&str> = below.iter().map(|o| o.id.as_str()).collect();
            ids.insert(id);
            Some((object.tier.as_str(), ids))
        }
        _ => None,
    };
    let mut found = Vec::new();
    let mut unknown = None;
    for (at, run) in runs.iter().enumerate() {
        match trace_run(run, target, scope.as_ref()) {
            Ok(trace) => found.push((at, trace)),
            // A closed period may have been calculated before an object existed.
            Err(e @ Error::NotFound(_)) => unknown = Some(e),
            Err(e) => return Err(e),
        }
    }
    match unknown {
        Some(e) if found.is_empty() => Err(e),
        _ => Ok(found),
    }
}

/// Explains a figure of one run.
pub fn trace(run: &Run, target: &TraceTarget) -> Result<Trace, Error> {
    let mut found = trace_all(&[run], target)?;
    Ok(found.pop().map(|(_, trace)| trace).unwrap_or_default())
}

/// The tier and the objects that a figure about objects covers.
type Scope<'a> = (&'a str, BTreeSet<&'a str>);

/// An object may be reached along several paths; each step adds up
/// everything that one rule moved between two objects for this figure.
fn trace_run(run: &Run, target: &TraceTarget, scope: Option<&Scope>) -> Result<Trace, Error> {
    // What the figure takes from each cell, settled from the last object calculated backwards.
    let mut wanted: BTreeMap<(std::cmp::Reverse<u32>, u32), Decimal> = BTreeMap::new();
    let place = |cell: u32| {
        let rank = match run.cells[cell as usize].place {
            Place::Ledger => 0,
            Place::Object(o) => run.objects[o as usize].rank,
        };
        (std::cmp::Reverse(rank), cell)
    };
    let mut steps: Vec<TraceStep> = Vec::new();
    let mut step_index: HashMap<(u32, u32, u32, Decimal, Decimal), usize> = HashMap::new();
    let mut step = |flow: u32, amount: Decimal| {
        let f = &run.flows[flow as usize];
        let (Place::Object(from), Place::Object(to)) = (
            run.cells[f.from as usize].place,
            run.cells[f.to as usize].place,
        ) else {
            return;
        };
        let at = *step_index
            .entry((from, to, f.rule, f.weight, f.weight_total))
            .or_insert_with(|| {
                steps.push(TraceStep {
                    from,
                    to,
                    rule: RuleRef::Allocation(f.rule),
                    amount: Decimal::ZERO,
                    weight: f.weight,
                    weight_total: f.weight_total,
                });
                steps.len() - 1
            });
        steps[at].amount += amount;
    };
    let mut amount = Decimal::ZERO;
    let mut from_lines: HashMap<u32, Decimal> = HashMap::new();
    let mut want = |cell: u32, part: Decimal, amount: &mut Decimal| {
        *amount += part;
        *wanted.entry(place(cell)).or_default() += part;
    };
    let index = |id: &Id| {
        run.object_index(id)
            .ok_or_else(|| Error::NotFound(format!("cost object \"{id}\"")))
    };

    match target {
        TraceTarget::Object(_) | TraceTarget::Arrived(_) => {
            let (tier, ids) = scope.expect("a figure about objects has a scope");
            let objects: BTreeSet<u32> = (0u32..)
                .zip(&run.objects)
                .filter(|(_, o)| run.model.tiers[o.tier].id == *tier && ids.contains(o.id.as_str()))
                .map(|(i, _)| i)
                .collect();
            let inside = |cell: u32| matches!(run.cells[cell as usize].place, Place::Object(o) if objects.contains(&o));
            if matches!(target, TraceTarget::Object(_)) {
                // Taking out what peers were given keeps a line from counting twice in a group.
                let mut net: BTreeMap<u32, Decimal> = (0u32..)
                    .zip(&run.cells)
                    .filter(|(i, _)| inside(*i))
                    .map(|(i, cell)| (i, cell.arrived()))
                    .collect();
                for f in run.flows.iter().filter(|f| inside(f.from)) {
                    if run.tier_of(f.from) == run.tier_of(f.to) {
                        *net.entry(f.from).or_default() -= f.amount;
                    }
                }
                for (cell, part) in net {
                    want(cell, part, &mut amount);
                }
            } else {
                for (i, cell) in (0u32..).zip(&run.cells).filter(|(i, _)| inside(*i)) {
                    if !cell.from_lines.is_zero() {
                        amount += cell.from_lines;
                        from_lines.insert(i, cell.from_lines);
                    }
                }
                for (i, f) in (0u32..).zip(&run.flows).filter(|(_, f)| inside(f.to)) {
                    if run.tier_of(f.from) != run.tier_of(f.to) {
                        step(i, f.amount);
                        want(f.from, f.amount, &mut amount);
                    }
                }
            }
        }
        TraceTarget::Move { from, to } => {
            let (from, to) = (Place::Object(index(from)?), Place::Object(index(to)?));
            for (i, f) in run.flows.iter().enumerate() {
                if run.cells[f.from as usize].place == from && run.cells[f.to as usize].place == to
                {
                    step(i as u32, f.amount);
                    want(f.from, f.amount, &mut amount);
                }
            }
        }
        TraceTarget::Unallocated {
            object,
            reason,
            rule,
            detail,
        } => {
            let at = match object {
                Some(id) => Place::Object(index(id)?),
                None => Place::Ledger,
            };
            for item in &run.unallocated {
                let same_rule = rule
                    .as_deref()
                    .is_none_or(|id| item.rule.is_some_and(|r| run.rule_id(r) == id));
                if run.cells[item.cell as usize].place == at
                    && item.reason == *reason
                    && same_rule
                    && detail.as_deref().is_none_or(|d| d == &*item.detail)
                {
                    want(item.cell, item.amount, &mut amount);
                }
            }
        }
    }

    while let Some(((_, cell), part)) = wanted.pop_first() {
        if part.is_zero() {
            continue;
        }
        let inbound = run.inbound(cell);
        let own = run.cells[cell as usize].from_lines;
        let mut sizes = vec![own.abs()];
        sizes.extend(inbound.iter().map(|f| run.flows[*f as usize].amount.abs()));
        let parts = apportion(part, &sizes).ok_or(Error::Overflow)?;
        if !parts[0].is_zero() {
            *from_lines.entry(cell).or_default() += parts[0];
        }
        for (flow, part) in inbound.iter().zip(&parts[1..]) {
            if !part.is_zero() {
                step(*flow, *part);
                *wanted
                    .entry(place(run.flows[*flow as usize].from))
                    .or_default() += *part;
            }
        }
    }

    let mut lines_of: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for (b, batch) in run.batches.iter().enumerate() {
        for (line, cell) in batch.cells.iter().enumerate() {
            if from_lines.contains_key(cell) {
                lines_of
                    .entry(*cell)
                    .or_default()
                    .push((b as u32, line as u32));
            }
        }
    }
    let mut lines = Vec::new();
    for (cell, at) in lines_of {
        let sizes: Vec<Decimal> = at
            .iter()
            .map(|(b, line)| run.batches[*b as usize].amount(*line as usize).abs())
            .collect();
        let shares = apportion(from_lines[&cell], &sizes).ok_or(Error::Overflow)?;
        lines.extend(
            at.into_iter()
                .zip(shares)
                .filter(|(_, share)| !share.is_zero())
                .map(|((batch, line), share)| LineShare { batch, line, share }),
        );
    }
    lines.sort_unstable_by_key(|l| (std::cmp::Reverse(l.share.abs()), l.batch, l.line));
    Ok(Trace {
        amount,
        steps,
        lines,
    })
}
