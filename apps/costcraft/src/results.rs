//! What the pages show, calculated off the UI thread for one version, period and scenario.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use costcraft_core::*;

/// The selection in the top bar. `from` and `to` are equal for a single month.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct View {
    pub version: Id,
    pub from: Period,
    pub to: Period,
    pub scenario: Option<Id>,
}

impl View {
    /// The newest month of the first version that has any.
    pub fn start(state: &State) -> Self {
        let version = state
            .versions
            .iter()
            .find(|v| !state.periods(&v.id).is_empty())
            .or(state.versions.first())
            .map_or(String::new(), |v| v.id.clone());
        let at = newest(state, &version);
        Self {
            version,
            from: at,
            to: at,
            scenario: None,
        }
    }

    /// Follows changes that took away what was selected, such as an undone import.
    pub fn repair(&mut self, state: &State) {
        if !state.versions.iter().any(|v| v.id == self.version) {
            *self = Self::start(state);
        }
        if self.scenario.as_ref().is_some_and(|id| {
            !state
                .scenarios
                .iter()
                .any(|s| s.id == *id && s.version == self.version)
        }) {
            self.scenario = None;
        }
        let known = state.periods(&self.version);
        if !known.is_empty() && months(state, self).is_empty() {
            let at = newest(state, &self.version);
            (self.from, self.to) = (at, at);
        }
    }

    pub fn period_label(&self) -> String {
        if self.from == self.to {
            self.to.to_string()
        } else {
            format!("{} to {}", self.from, self.to)
        }
    }
}

fn newest(state: &State, version: &str) -> Period {
    let with_lines = state
        .batches
        .iter()
        .filter(|b| b.version == version)
        .map(|b| b.period)
        .max();
    with_lines
        .or(state.periods(version).last().copied())
        .unwrap_or(Period::new(2026, 1).expect("a month"))
}

/// The months of a selection that hold anything.
pub fn months(state: &State, view: &View) -> Vec<Period> {
    let mut list = state.periods(&view.version);
    list.retain(|p| view.from <= *p && *p <= view.to);
    list
}

/// Identifies a state of a document: the open document, then its revision.
pub type Stage = (u64, u64);

type Cached = HashMap<(Stage, RunKey), Result<Arc<Run>, Error>>;

/// Runs of the current stage, shared by every page that needs them.
#[derive(Clone, Default)]
pub struct RunCache(Arc<Mutex<Cached>>);

impl RunCache {
    fn run(&self, stage: Stage, state: &State, key: &RunKey) -> Result<Arc<Run>, Error> {
        let at = (stage, key.clone());
        if let Some(known) = self.0.lock().expect("no panic while held").get(&at) {
            return known.clone();
        }
        let result = run(state, key).map(Arc::new);
        let mut cache = self.0.lock().expect("no panic while held");
        cache.retain(|(s, _), _| s.0 == stage.0 && s.1 >= stage.1);
        cache.insert(at, result.clone());
        result
    }

    /// Runs every month of a selection, several at once.
    pub fn runs(&self, stage: Stage, state: &State, view: &View) -> Result<Vec<Arc<Run>>, Failure> {
        self.all(stage, state, &keys(state, view))
    }

    fn all(&self, stage: Stage, state: &State, keys: &[RunKey]) -> Result<Vec<Arc<Run>>, Failure> {
        std::thread::scope(|scope| {
            let handles: Vec<_> = keys
                .iter()
                .map(|key| (key.period, scope.spawn(|| self.run(stage, state, key))))
                .collect();
            handles
                .into_iter()
                .map(|(period, handle)| {
                    handle
                        .join()
                        .expect("the engine does not panic")
                        .map_err(|error| Failure { period, error })
                })
                .collect()
        })
    }

    /// The runs of a selection, and those that a report holds them against.
    pub fn sides(
        &self,
        stage: Stage,
        state: &State,
        view: &View,
        against: Option<&Against>,
    ) -> Result<Sides, String> {
        let keys = keys(state, view);
        let run = |keys: &[RunKey]| {
            self.all(stage, state, keys)
                .map_err(|f| format!("{}: {}", f.period, f.error))
        };
        Ok(Sides {
            runs: run(&keys)?,
            against: run(&against.map_or(vec![], |a| a.keys(&keys)))?,
        })
    }

    /// Answers a report for a selection.
    pub fn answer(
        &self,
        stage: Stage,
        state: &State,
        view: &View,
        report: &Report,
    ) -> Result<Answer, String> {
        let problems = report.problems(state);
        if !problems.is_empty() {
            return Err(problems.join("\n"));
        }
        let sides = self.sides(stage, state, view, report.against.as_ref())?;
        report
            .answer(state, &refs(&sides.runs), &refs(&sides.against))
            .map_err(|e| e.to_string())
    }
}

fn keys(state: &State, view: &View) -> Vec<RunKey> {
    months(state, view)
        .into_iter()
        .map(|period| RunKey {
            version: view.version.clone(),
            period,
            scenario: view.scenario.clone(),
        })
        .collect()
}

/// Both sides of a comparison. The second is empty when there is none.
pub struct Sides {
    pub runs: Vec<Arc<Run>>,
    pub against: Vec<Arc<Run>>,
}

pub fn refs(runs: &[Arc<Run>]) -> Vec<&Run> {
    runs.iter().map(|r| &**r).collect()
}

/// Why a selection has no figures.
#[derive(Clone, Debug)]
pub struct Failure {
    pub period: Period,
    pub error: Error,
}

/// The ledger lines that one assignment rule decides.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Claim {
    pub lines: usize,
    pub amount: Decimal,
}

pub struct TierView {
    pub id: Id,
    pub name: String,
    pub rows: Vec<ObjectRow>,
    /// The same rows as delivered: every column adds up.
    pub shown: Vec<ObjectCost>,
    pub net: Vec<Decimal>,
    pub total: ObjectCost,
    pub total_net: Decimal,
}

pub struct Results {
    /// What these figures were calculated for; pages use it to know when to rebuild a table.
    pub key: (Stage, View),
    pub runs: Vec<Arc<Run>>,
    pub model: Arc<Model>,
    pub total: Decimal,
    pub stopped: Decimal,
    /// The same as shown everywhere: with what reached the last tier it makes the ledger total.
    pub stopped_shown: Decimal,
    /// Each of `unallocated` as shown. Together they make `stopped_shown`.
    pub stops_shown: Vec<Decimal>,
    pub reconciliation: Vec<TierRow>,
    pub unallocated: Vec<UnallocatedRow>,
    pub tiers: Vec<TierView>,
    pub rules: HashMap<Id, RuleRow>,
    pub claims: HashMap<Id, Claim>,
    pub moves: Vec<MoveRow>,
    /// Exact cost of every leaf object over all months, whatever tier it was in.
    pub costs: BTreeMap<Id, ObjectCost>,
    /// For each run, the entry of its `unallocated` that explains a cell at the ledger.
    pub stops: Vec<HashMap<u32, usize>>,
}

impl Results {
    pub fn decimals(&self) -> u8 {
        self.model.settings.decimals
    }

    pub fn tier(&self, id: &str) -> Option<&TierView> {
        self.tiers.iter().find(|t| t.id == id)
    }

    pub fn object_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.model
            .objects
            .get(id)
            .or_else(|| self.runs.iter().find_map(|r| r.model.objects.get(id)))
            .map_or(id, |o| &o.name)
    }

    /// Where a line went: an object, or the reason it stopped at the ledger.
    pub fn destination(&self, run: usize, batch: usize, line: usize) -> Destination<'_> {
        let r = &self.runs[run];
        let cell = r.batches[batch].cells[line];
        match r.cells[cell as usize].place {
            Place::Object(o) => Destination::Object(r.object_name(o)),
            Place::Ledger => {
                let at = self.stops[run].get(&cell).map(|i| &r.unallocated[*i]);
                Destination::Stopped(at.map_or(Reason::NoMatch, |u| u.reason))
            }
        }
    }
}

pub enum Destination<'a> {
    Object(&'a str),
    Stopped(Reason),
}

/// The part of a total that is shown as what the other parts leave, so that together they make
/// the total as shown.
pub fn rest_shown(total: Decimal, others: &[Decimal], decimals: u8) -> Decimal {
    let others: Decimal = others.iter().map(|d| d.round(decimals)).sum();
    total.round(decimals) - others
}

/// Rounds a column to a total that another figure on screen settles.
pub fn deliver_to(total: Decimal, values: &[Decimal], decimals: u8) -> Vec<Decimal> {
    let (sum, mut shown) = deliver(values, decimals);
    let largest = (0..values.len()).max_by_key(|i| values[*i].abs());
    if let Some(i) = largest {
        shown[i] += total - sum;
    }
    shown
}

/// Siblings from the largest cost down, each still followed by its own children.
fn largest_first(rows: Vec<ObjectRow>) -> Vec<ObjectRow> {
    let mut path = Vec::new();
    let mut keyed: Vec<_> = rows
        .into_iter()
        .map(|row| {
            path.truncate(row.depth);
            path.push((
                std::cmp::Reverse(row.cost.net()),
                row.name.clone(),
                row.id.clone(),
            ));
            (path.clone(), row)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.into_iter().map(|(_, row)| row).collect()
}

fn tier_view(runs: &[&Run], tier: &Tier, decimals: u8) -> TierView {
    let rows = largest_first(tier_table(runs, &tier.id));
    let column = |value: &dyn Fn(&ObjectCost) -> Decimal| {
        let list: Vec<_> = rows.iter().map(|r| (r.depth, value(&r.cost))).collect();
        deliver_tree(&list, decimals)
    };
    let arrived = column(&|c| c.arrived);
    let from_peers = column(&|c| c.from_peers);
    let to_peers = column(&|c| c.to_peers);
    let passed_on = column(&|c| c.passed_on);
    let unallocated = column(&|c| c.unallocated);
    let (total_net, net) = column(&|c| c.net());
    TierView {
        id: tier.id.clone(),
        name: tier.name.clone(),
        shown: (0..rows.len())
            .map(|i| ObjectCost {
                arrived: arrived.1[i],
                from_peers: from_peers.1[i],
                to_peers: to_peers.1[i],
                passed_on: passed_on.1[i],
                unallocated: unallocated.1[i],
            })
            .collect(),
        total: ObjectCost {
            arrived: arrived.0,
            from_peers: from_peers.0,
            to_peers: to_peers.0,
            passed_on: passed_on.0,
            unallocated: unallocated.0,
        },
        rows,
        net,
        total_net,
    }
}

/// The lines each assignment rule decides in a run, for the rules as given.
pub fn claims(run: &Run, rules: &[AssignmentRule]) -> Vec<Claim> {
    let mut out = vec![Claim::default(); rules.len()];
    for batch in &run.batches {
        let lines = &batch.batch.lines;
        // Each test is decided once per distinct value.
        type Column<'a> = (Option<&'a costcraft_core::Column>, Vec<bool>);
        let column = |dimension: &str, holds: &dyn Fn(&str) -> bool| -> Column {
            match lines.dimensions.get(dimension) {
                Some(c) => (Some(c), c.values().iter().map(|v| holds(v)).collect()),
                None => (None, vec![holds("")]),
            }
        };
        let compiled: Vec<(usize, Vec<Column>)> = rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.valid.covers(run.key.period))
            .map(|(i, rule)| {
                let mut tests: Vec<Column> = rule
                    .when
                    .0
                    .iter()
                    .map(|c| column(&c.dimension, &|v| c.test.holds(v)))
                    .collect();
                if let Placement::Follow(d) = &rule.to {
                    tests.push(column(d, &|v| !fold(v).is_empty()));
                }
                (i, tests)
            })
            .collect();
        for line in 0..lines.len() {
            let hit = compiled.iter().find(|(_, tests)| {
                tests
                    .iter()
                    .all(|(c, ok)| ok[c.map_or(0, |c| c.codes()[line] as usize)])
            });
            if let Some((i, _)) = hit {
                out[*i].lines += 1;
                out[*i].amount += batch.amount(line);
            }
        }
    }
    out
}

pub fn build(key: (Stage, View), runs: Vec<Arc<Run>>, model: Arc<Model>) -> Results {
    let refs = refs(&runs);
    let decimals = model.settings.decimals;
    let mut claimed: HashMap<Id, Claim> = HashMap::new();
    for run in &refs {
        let rules = &run.model.assignment_rules;
        for (rule, claim) in rules.iter().zip(claims(run, rules)) {
            let entry = claimed.entry(rule.id.clone()).or_default();
            entry.lines += claim.lines;
            entry.amount += claim.amount;
        }
    }
    let unallocated = unallocated_table(&refs);
    let total = ledger_total(&refs);
    let stops: Vec<Decimal> = unallocated.iter().map(|u| u.amount).collect();
    let stopped = stops.iter().copied().sum();
    let stopped_shown = rest_shown(total, &[total - stopped], decimals);
    Results {
        key,
        total,
        stopped,
        stopped_shown,
        stops_shown: deliver_to(stopped_shown, &stops, decimals),
        reconciliation: reconciliation(&refs),
        unallocated,
        tiers: model
            .tiers
            .iter()
            .map(|t| tier_view(&refs, t, decimals))
            .collect(),
        rules: rule_table(&refs)
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect(),
        claims: claimed,
        moves: moves(&refs),
        costs: object_costs(&refs),
        stops: refs
            .iter()
            .map(|r| {
                r.unallocated
                    .iter()
                    .enumerate()
                    .filter(|(_, u)| r.cells[u.cell as usize].place == Place::Ledger)
                    .map(|(i, u)| (u.cell, i))
                    .collect()
            })
            .collect(),
        model,
        runs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_total_is_what_its_two_parts_show() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        // Both halves would round up on their own.
        let stopped = rest_shown(d("12.01"), &[d("10.005")], 2);
        assert_eq!(stopped, d("2.00"));
        let shown = deliver_to(stopped, &[d("1.5"), d("0.505")], 2);
        assert_eq!(shown.into_iter().sum::<Decimal>(), stopped);
    }
}
