//! Tables read from one run, or from several periods added together.
//!
//! Figures are exact here. Callers round what they deliver with [`crate::deliver`].

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::engine::{Place, Reason, RuleRef, Run};
use crate::{Decimal, Id};

/// One stage of the reconciliation: what arrived plus what stopped before is the ledger total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TierRow {
    /// Absent for the ledger itself.
    pub tier: Option<Id>,
    pub name: String,
    pub arrived: Decimal,
    pub charges: Decimal,
    pub credits: Decimal,
    pub unallocated_before: Decimal,
    /// The ledger total of periods closed with a model that had no such tier. With `arrived` and
    /// `unallocated_before` it makes the ledger total.
    pub without_tier: Decimal,
    /// The part of `arrived` on pass-through objects.
    pub pass_through: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ObjectRow {
    pub id: Id,
    pub name: String,
    pub depth: usize,
    /// A parent row is the sum of the rows below it.
    pub is_parent: bool,
    pub pass_through: bool,
    #[serde(flatten)]
    pub cost: ObjectCost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ObjectCost {
    /// From the previous tier, or from the ledger.
    pub arrived: Decimal,
    pub from_peers: Decimal,
    pub to_peers: Decimal,
    pub passed_on: Decimal,
    pub unallocated: Decimal,
}

impl ObjectCost {
    /// The object's cost after peer allocations. Over a tier these add up to what arrived.
    pub fn net(&self) -> Decimal {
        self.arrived + self.from_peers - self.to_peers
    }

    fn add(&mut self, other: &Self) {
        self.arrived += other.arrived;
        self.from_peers += other.from_peers;
        self.to_peers += other.to_peers;
        self.passed_on += other.passed_on;
        self.unallocated += other.unallocated;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleRow {
    pub id: Id,
    pub name: String,
    pub tier: Id,
    pub moved: Decimal,
    pub unallocated: Decimal,
    pub warnings: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnallocatedRow {
    /// Tier and object where the cost stopped. Absent at the ledger.
    pub tier: Option<Id>,
    pub object: Option<Id>,
    pub object_name: String,
    pub reason: Reason,
    pub rule: Option<Id>,
    pub rule_name: String,
    pub detail: String,
    pub amount: Decimal,
}

/// What one object received from another, or from the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveRow {
    pub from: Option<Id>,
    pub to: Id,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompareRow {
    pub tier: Id,
    /// Absent for the cost that stopped before the tier.
    pub object: Option<Id>,
    pub name: String,
    pub a: Decimal,
    pub b: Decimal,
}

impl CompareRow {
    pub fn delta(&self) -> Decimal {
        self.b - self.a
    }
}

pub fn ledger_total(runs: &[&Run]) -> Decimal {
    runs.iter().map(|r| r.ledger_total).sum()
}

/// The ledger, then each tier. Empty without runs.
pub fn reconciliation(runs: &[&Run]) -> Vec<TierRow> {
    let Some(newest) = runs.last() else {
        return vec![];
    };
    let mut rows: Vec<TierRow> = std::iter::once((None, "Ledger".to_string()))
        .chain(
            newest
                .model
                .tiers
                .iter()
                .map(|t| (Some(t.id.clone()), t.name.clone())),
        )
        .map(|(tier, name)| TierRow {
            tier,
            name,
            arrived: Decimal::ZERO,
            charges: Decimal::ZERO,
            credits: Decimal::ZERO,
            unallocated_before: Decimal::ZERO,
            without_tier: Decimal::ZERO,
            pass_through: Decimal::ZERO,
        })
        .collect();
    for run in runs {
        // Row of each of the run's tiers: a closed period may have had others.
        let row_of: Vec<Option<usize>> = run
            .model
            .tiers
            .iter()
            .map(|t| rows.iter().position(|r| r.tier.as_ref() == Some(&t.id)))
            .collect();
        for row in rows.iter_mut().skip(1) {
            if !run
                .model
                .tiers
                .iter()
                .any(|t| Some(&t.id) == row.tier.as_ref())
            {
                row.without_tier += run.ledger_total;
            }
        }
        let mut add = |row: usize, amount: Decimal, pass_through: bool| {
            let row = &mut rows[row];
            row.arrived += amount;
            *(if amount.is_negative() {
                &mut row.credits
            } else {
                &mut row.charges
            }) += amount;
            if pass_through {
                row.pass_through += amount;
            }
        };
        for cell in &run.cells {
            add(0, cell.from_lines, false);
            if let Place::Object(o) = cell.place {
                let object = &run.objects[o as usize];
                if let Some(row) = row_of[object.tier] {
                    add(row, cell.from_before, object.pass_through);
                }
            }
        }
        for item in &run.unallocated {
            let after = run.tier_of(item.cell).map_or(0, |t| t + 1);
            for row in row_of.iter().skip(after).flatten() {
                rows[*row].unallocated_before += item.amount;
            }
        }
    }
    rows
}

/// Cost of every leaf object by id, over all runs and tiers.
///
/// An object may have been in another tier when an older period was closed; for the figures of
/// one tier use [`tier_costs`].
pub fn object_costs(runs: &[&Run]) -> BTreeMap<Id, ObjectCost> {
    costs_where(runs, |_| true)
}

/// Cost of every leaf object that was in `tier`, over all runs.
pub fn tier_costs(runs: &[&Run], tier: &str) -> BTreeMap<Id, ObjectCost> {
    costs_where(runs, |t| t == tier)
}

fn costs_where(runs: &[&Run], wanted: impl Fn(&str) -> bool) -> BTreeMap<Id, ObjectCost> {
    let mut out: BTreeMap<Id, ObjectCost> = BTreeMap::new();
    for run in runs {
        let mut costs = vec![ObjectCost::default(); run.objects.len()];
        let object = |cell: u32| match run.cells[cell as usize].place {
            Place::Object(o) => Some(o as usize),
            Place::Ledger => None,
        };
        for (i, cell) in run.cells.iter().enumerate() {
            if let Some(o) = object(i as u32) {
                costs[o].arrived += cell.from_before;
                costs[o].from_peers += cell.from_peers;
            }
        }
        for flow in &run.flows {
            if let (Some(from), Some(to)) = (object(flow.from), object(flow.to)) {
                if run.objects[from].tier == run.objects[to].tier {
                    costs[from].to_peers += flow.amount;
                } else {
                    costs[from].passed_on += flow.amount;
                }
            }
        }
        for item in &run.unallocated {
            if let Some(o) = object(item.cell) {
                costs[o].unallocated += item.amount;
            }
        }
        for (object, cost) in run.objects.iter().zip(&costs) {
            if !wanted(&run.model.tiers[object.tier].id) {
                continue;
            }
            out.entry(object.id.clone()).or_default().add(cost);
        }
    }
    out
}

/// Rounds a column in which some rows are the sum of those below them. `rows` holds the depth
/// and exact value of each, parents first.
pub fn deliver_tree(rows: &[(usize, Decimal)], decimals: u8) -> (Decimal, Vec<Decimal>) {
    let mut own: Vec<Decimal> = rows.iter().map(|r| r.1).collect();
    let mut below: Vec<Decimal> = Vec::new();
    for (i, (depth, value)) in rows.iter().enumerate().rev() {
        below.resize(below.len().max(depth + 2), Decimal::ZERO);
        own[i] -= std::mem::take(&mut below[depth + 1]);
        below[*depth] += *value;
    }
    let (total, mut shown) = crate::deliver(&own, decimals);
    below.fill(Decimal::ZERO);
    for (i, (depth, _)) in rows.iter().enumerate().rev() {
        shown[i] += std::mem::take(&mut below[depth + 1]);
        below[*depth] += shown[i];
    }
    (total, shown)
}

/// The objects of a tier with parents above their children.
pub fn tier_table(runs: &[&Run], tier: &str) -> Vec<ObjectRow> {
    let Some(newest) = runs.last() else {
        return vec![];
    };
    let costs = tier_costs(runs, tier);
    // Older closed models may hold objects that the newest lacks; those are listed flat.
    let mut members: BTreeMap<&str, &crate::CostObject> = BTreeMap::new();
    for run in runs {
        members.extend(
            run.model
                .objects
                .values()
                .filter(|o| o.tier == tier)
                .map(|o| (o.id.as_str(), o)),
        );
    }
    let mut children: BTreeMap<Option<&str>, Vec<&crate::CostObject>> = BTreeMap::new();
    for object in members.values() {
        let known = newest
            .model
            .objects
            .get(&object.id)
            .is_some_and(|o| o.tier == tier);
        let parent = object
            .parent
            .as_deref()
            .filter(|p| known && members.contains_key(p));
        children.entry(parent).or_default().push(object);
    }
    fn walk(
        parent: Option<&str>,
        depth: usize,
        children: &BTreeMap<Option<&str>, Vec<&crate::CostObject>>,
        costs: &BTreeMap<Id, ObjectCost>,
        out: &mut Vec<ObjectRow>,
    ) -> ObjectCost {
        let mut sum = ObjectCost::default();
        for object in children.get(&parent).into_iter().flatten() {
            let at = out.len();
            out.push(ObjectRow {
                id: object.id.clone(),
                name: object.name.clone(),
                depth,
                is_parent: children.contains_key(&Some(object.id.as_str())),
                pass_through: object.pass_through,
                cost: ObjectCost::default(),
            });
            let mut cost = walk(Some(&object.id), depth + 1, children, costs, out);
            if let Some(own) = costs.get(&object.id) {
                cost.add(own);
            }
            out[at].cost = cost;
            sum.add(&cost);
        }
        sum
    }
    let mut out = Vec::new();
    walk(None, 0, &children, &costs, &mut out);
    out
}

/// Every allocation rule with what it did: those of the newest model in order, then those that
/// only older closed periods still had.
pub fn rule_table(runs: &[&Run]) -> Vec<RuleRow> {
    let Some(newest) = runs.last() else {
        return vec![];
    };
    let mut rows: Vec<RuleRow> = Vec::new();
    for run in std::iter::once(newest).chain(runs) {
        for r in &run.model.allocation_rules {
            if !rows.iter().any(|row| row.id == r.id) {
                rows.push(RuleRow {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    tier: r.tier.clone(),
                    moved: Decimal::ZERO,
                    unallocated: Decimal::ZERO,
                    warnings: 0,
                });
            }
        }
    }
    for run in runs {
        let row_of: Vec<Option<usize>> = run
            .model
            .allocation_rules
            .iter()
            .map(|r| rows.iter().position(|row| row.id == r.id))
            .collect();
        for flow in &run.flows {
            if let Some(row) = row_of[flow.rule as usize] {
                rows[row].moved += flow.amount;
            }
        }
        for item in &run.unallocated {
            if let Some(RuleRef::Allocation(rule)) = item.rule
                && let Some(row) = row_of[rule as usize]
            {
                rows[row].unallocated += item.amount;
            }
        }
        for warning in &run.warnings {
            if let Some(row) = row_of[warning.rule as usize] {
                rows[row].warnings += 1;
            }
        }
    }
    rows
}

/// Unallocated cost by place, reason and cause, largest first.
pub fn unallocated_table(runs: &[&Run]) -> Vec<UnallocatedRow> {
    let mut rows: BTreeMap<(Option<Id>, Reason, Option<Id>, String), UnallocatedRow> =
        BTreeMap::new();
    for run in runs {
        for item in &run.unallocated {
            let object = match run.cells[item.cell as usize].place {
                Place::Object(o) => Some(o),
                Place::Ledger => None,
            };
            let id = object.map(|o| run.objects[o as usize].id.clone());
            let rule = item.rule.map(|r| run.rule_id(r).to_string());
            let detail = item.detail.to_string();
            rows.entry((id.clone(), item.reason, rule.clone(), detail.clone()))
                .or_insert_with(|| UnallocatedRow {
                    tier: object.map(|o| run.model.tiers[run.objects[o as usize].tier].id.clone()),
                    object_name: object.map_or("Ledger".into(), |o| run.object_name(o).into()),
                    object: id,
                    reason: item.reason,
                    rule_name: item.rule.map_or(String::new(), |r| run.rule_name(r).into()),
                    rule,
                    detail,
                    amount: Decimal::ZERO,
                })
                .amount += item.amount;
        }
    }
    let mut rows: Vec<UnallocatedRow> = rows.into_values().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.amount.abs()));
    rows
}

/// Moves between objects, and from the ledger to the first tier, in a stable order.
pub fn moves(runs: &[&Run]) -> Vec<MoveRow> {
    let mut sums: BTreeMap<(Option<Id>, Id), Decimal> = BTreeMap::new();
    for run in runs {
        let id = |o: u32| run.objects[o as usize].id.clone();
        for cell in &run.cells {
            if let Place::Object(o) = cell.place
                && !cell.from_lines.is_zero()
            {
                *sums.entry((None, id(o))).or_default() += cell.from_lines;
            }
        }
        let mut by_index: BTreeMap<(u32, u32), Decimal> = BTreeMap::new();
        for flow in &run.flows {
            let (from, to) = (&run.cells[flow.from as usize], &run.cells[flow.to as usize]);
            if let (Place::Object(from), Place::Object(to)) = (from.place, to.place) {
                *by_index.entry((from, to)).or_default() += flow.amount;
            }
        }
        for ((from, to), amount) in by_index {
            *sums.entry((Some(id(from)), id(to))).or_default() += amount;
        }
    }
    sums.into_iter()
        .map(|((from, to), amount)| MoveRow { from, to, amount })
        .collect()
}

/// Two results side by side at every tier, such as budget and actuals: the tiers of `b`, then
/// those that only `a` has.
///
/// Each tier ends with the cost that stopped before it, and with periods whose model had no such
/// tier, so its rows add up to both ledger totals.
pub fn compare(a: &[&Run], b: &[&Run]) -> Vec<CompareRow> {
    let mut tiers: Vec<&crate::Tier> = Vec::new();
    for run in [b.last(), a.last()].into_iter().flatten() {
        for tier in &run.model.tiers {
            if !tiers.iter().any(|t| t.id == tier.id) {
                tiers.push(tier);
            }
        }
    }
    let (rec_a, rec_b) = (reconciliation(a), reconciliation(b));
    let mut rows = Vec::new();
    for tier in tiers {
        let (costs_a, costs_b) = (tier_costs(a, &tier.id), tier_costs(b, &tier.id));
        let ids: BTreeSet<&Id> = costs_a.keys().chain(costs_b.keys()).collect();
        for id in ids {
            let object = b
                .iter()
                .rev()
                .chain(a.iter().rev())
                .find_map(|run| run.model.objects.get(id));
            let net = |costs: &BTreeMap<Id, ObjectCost>| {
                costs.get(id).map_or(Decimal::ZERO, ObjectCost::net)
            };
            rows.push(CompareRow {
                tier: tier.id.clone(),
                object: Some(id.clone()),
                name: object.map_or(id, |o| &o.name).clone(),
                a: net(&costs_a),
                b: net(&costs_b),
            });
        }
        let rest = |rows: &[TierRow], runs: &[&Run]| {
            rows.iter()
                .find(|r| r.tier.as_ref() == Some(&tier.id))
                .map_or((Decimal::ZERO, ledger_total(runs)), |r| {
                    (r.unallocated_before, r.without_tier)
                })
        };
        let ((before_a, without_a), (before_b, without_b)) = (rest(&rec_a, a), rest(&rec_b, b));
        rows.push(CompareRow {
            tier: tier.id.clone(),
            object: None,
            name: "Unallocated before this tier".into(),
            a: before_a,
            b: before_b,
        });
        if !without_a.is_zero() || !without_b.is_zero() {
            rows.push(CompareRow {
                tier: tier.id.clone(),
                object: None,
                name: "Periods without this tier".into(),
                a: without_a,
                b: without_b,
            });
        }
    }
    rows
}
