//! Runs the ledger of one version and period through the model (ADR 0001 to 0005).
//!
//! Cost is held in cells: one per cost object, combination of carried dimension values and sign.
//! Keeping charges and credits apart makes every share in a trace a share of like with like.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunKey {
    pub version: Id,
    pub period: Period,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario: Option<Id>,
}

/// The result of a calculation. Objects, rules and cells are referred to by index.
#[derive(Debug, Clone)]
pub struct Run {
    pub key: RunKey,
    /// The model it ran through, with the scenario's changes if any.
    pub model: Arc<Model>,
    pub ledger_total: Decimal,
    /// The cost objects that can hold cost, by tier and id.
    pub objects: Vec<RunObject>,
    pub cells: Vec<Cell>,
    pub flows: Vec<Flow>,
    pub unallocated: Vec<Unallocated>,
    pub warnings: Vec<Warning>,
    pub batches: Vec<RunBatch>,
    /// `flows` by destination: `inbound[inbound_start[c]..inbound_start[c + 1]]`.
    inbound_start: Vec<u32>,
    inbound: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct RunObject {
    pub id: Id,
    pub tier: usize,
    pub pass_through: bool,
    /// Position in the order of calculation: cost only moves to a higher one.
    pub(crate) rank: u32,
}

#[derive(Debug, Clone)]
pub struct RunBatch {
    pub batch: Arc<Batch>,
    /// The cell each line went to.
    pub cells: Vec<u32>,
    /// Amounts in the reporting currency, when they differ from the lines' own.
    converted: Option<Vec<Decimal>>,
}

impl RunBatch {
    /// The amount of a line in the reporting currency, as calculated.
    pub fn amount(&self, line: usize) -> Decimal {
        self.converted.as_ref().unwrap_or(&self.batch.lines.amounts)[line]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// Stopped before the first tier.
    Ledger,
    Object(u32),
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub place: Place,
    /// Everything in the cell has this sign.
    pub negative: bool,
    /// From ledger lines.
    pub from_lines: Decimal,
    /// From the previous tier, or from ledger lines in the first.
    pub from_before: Decimal,
    pub from_peers: Decimal,
}

impl Cell {
    pub fn arrived(&self) -> Decimal {
        self.from_before + self.from_peers
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Flow {
    pub from: u32,
    pub to: u32,
    pub rule: u32,
    pub amount: Decimal,
    /// The driver value, percentage or fixed amount of the target, and the whole it is a part
    /// of. A followed dimension takes everything: 1 of 1.
    pub weight: Decimal,
    pub weight_total: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NoMatch,
    Excluded,
    NoRule,
    NoTarget,
    UnknownValue,
    MissingDriver,
    NegativeDriver,
    AboveAvailable,
    HeldBack,
}

impl Reason {
    pub const ALL: [Reason; 9] = [
        Reason::NoMatch,
        Reason::Excluded,
        Reason::NoRule,
        Reason::NoTarget,
        Reason::UnknownValue,
        Reason::MissingDriver,
        Reason::NegativeDriver,
        Reason::AboveAvailable,
        Reason::HeldBack,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Reason::NoMatch => "No match",
            Reason::Excluded => "Excluded by choice",
            Reason::NoRule => "No rule",
            Reason::NoTarget => "No target",
            Reason::UnknownValue => "Unknown value",
            Reason::MissingDriver => "Missing driver",
            Reason::NegativeDriver => "Negative driver",
            Reason::AboveAvailable => "Shares above what is available",
            Reason::HeldBack => "Held back on purpose",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleRef {
    Assignment(u32),
    Allocation(u32),
}

/// Cost of one cell that stopped there.
#[derive(Debug, Clone)]
pub struct Unallocated {
    pub cell: u32,
    pub reason: Reason,
    pub rule: Option<RuleRef>,
    /// What to look at, such as the unknown value or the objects with a negative driver.
    pub detail: Arc<str>,
    pub amount: Decimal,
}

/// Something that did not stop cost but that a person should know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// Index in the model's allocation rules.
    pub rule: u32,
    /// The source object, when only it is concerned.
    pub object: Option<u32>,
    pub reason: Reason,
    /// The objects without a driver value.
    pub missing: Vec<u32>,
    pub detail: String,
}

impl Run {
    pub fn object_index(&self, id: &str) -> Option<u32> {
        self.objects
            .iter()
            .position(|o| o.id == id)
            .map(|i| i as u32)
    }

    pub fn object_name(&self, index: u32) -> &str {
        let id = &self.objects[index as usize].id;
        self.model.objects.get(id).map_or(id, |o| &o.name)
    }

    pub fn rule_id(&self, rule: RuleRef) -> &str {
        match rule {
            RuleRef::Assignment(i) => &self.model.assignment_rules[i as usize].id,
            RuleRef::Allocation(i) => &self.model.allocation_rules[i as usize].id,
        }
    }

    pub fn rule_name(&self, rule: RuleRef) -> &str {
        match rule {
            RuleRef::Assignment(i) => &self.model.assignment_rules[i as usize].name,
            RuleRef::Allocation(i) => &self.model.allocation_rules[i as usize].name,
        }
    }

    pub fn tier_of(&self, cell: u32) -> Option<usize> {
        match self.cells[cell as usize].place {
            Place::Ledger => None,
            Place::Object(o) => Some(self.objects[o as usize].tier),
        }
    }

    pub(crate) fn inbound(&self, cell: u32) -> &[u32] {
        let at = cell as usize;
        &self.inbound[self.inbound_start[at] as usize..self.inbound_start[at + 1] as usize]
    }

    /// Checks the result against itself, from lines and flows up. Empty means it reconciles.
    pub fn check(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut incoming = vec![Decimal::ZERO; self.cells.len()];
        let mut lines = vec![Decimal::ZERO; self.cells.len()];
        let mut outgoing = vec![Decimal::ZERO; self.cells.len()];
        for batch in &self.batches {
            for (line, cell) in batch.cells.iter().enumerate() {
                lines[*cell as usize] += batch.amount(line);
            }
        }
        let total: Decimal = lines.iter().copied().sum();
        if total != self.ledger_total {
            out.push(format!(
                "lines add up to {total}, not {}",
                self.ledger_total
            ));
        }
        for flow in &self.flows {
            incoming[flow.to as usize] += flow.amount;
            outgoing[flow.from as usize] += flow.amount;
        }
        for item in &self.unallocated {
            outgoing[item.cell as usize] += item.amount;
        }
        let last = self.model.tiers.len().checked_sub(1);
        let mut delivered = Decimal::ZERO;
        for (i, cell) in self.cells.iter().enumerate() {
            if cell.from_lines != lines[i] || cell.arrived() != lines[i] + incoming[i] {
                out.push(format!("cell {i} does not hold what arrived"));
            }
            let held = cell.arrived() - outgoing[i];
            let wrong_sign = !held.is_zero() && held.is_negative() != cell.negative;
            if self.tier_of(i as u32).is_some() && self.tier_of(i as u32) == last {
                delivered += held;
                if wrong_sign {
                    out.push(format!("cell {i} gave away more than it held"));
                }
            } else if !held.is_zero() {
                out.push(format!("cell {i} still holds {held}"));
            }
        }
        let stopped: Decimal = self.unallocated.iter().map(|u| u.amount).sum();
        if delivered + stopped != self.ledger_total {
            out.push(format!(
                "delivered {delivered} and unallocated {stopped} do not add up to {}",
                self.ledger_total
            ));
        }
        out
    }
}

/// Values of one dimension, folded, with the first spelling seen. Code 0 is the empty value.
struct Dictionary {
    codes: HashMap<String, u32>,
    values: Vec<String>,
}

impl Dictionary {
    fn new() -> Self {
        Self {
            codes: HashMap::from([(String::new(), 0)]),
            values: vec![String::new()],
        }
    }

    fn code(&mut self, value: &str) -> u32 {
        let next = self.values.len() as u32;
        let code = *self.codes.entry(fold(value)).or_insert(next);
        if code == next {
            self.values.push(value.trim().to_string());
        }
        code
    }
}

const NONE: u32 = u32::MAX;

/// About 4 GB. A plausible large model needs a tenth of it.
const MAX_FLOWS: usize = 40_000_000;

struct Builder {
    tiers: usize,
    objects: Vec<RunObject>,
    cells: Vec<Cell>,
    keys: Vec<Box<[u32]>>,
    index: Vec<[HashMap<Box<[u32]>, u32>; 2]>,
    by_object: Vec<Vec<u32>>,
    flows: Vec<Flow>,
    unallocated: Vec<Unallocated>,
    warnings: Vec<Warning>,
    warned: HashSet<(u32, u32, Reason, Arc<str>)>,
    /// For each object, which carried dimensions its cells tell apart.
    keeps: Vec<Vec<bool>>,
}

impl Builder {
    fn cell(&mut self, object: u32, key: &[u32], negative: bool) -> u32 {
        if let Some(cell) = self.index[object as usize][usize::from(negative)].get(key) {
            return *cell;
        }
        let cell = self.new_cell(Place::Object(object), key, negative);
        self.index[object as usize][usize::from(negative)].insert(key.into(), cell);
        self.by_object[object as usize].push(cell);
        cell
    }

    fn new_cell(&mut self, place: Place, key: &[u32], negative: bool) -> u32 {
        self.cells.push(Cell {
            place,
            negative,
            from_lines: Decimal::ZERO,
            from_before: Decimal::ZERO,
            from_peers: Decimal::ZERO,
        });
        self.keys.push(key.into());
        self.cells.len() as u32 - 1
    }

    fn stop(&mut self, cell: u32, reason: Reason, rule: u32, detail: &Arc<str>, amount: Decimal) {
        if amount.is_zero() {
            return;
        }
        let rule = (rule != NONE).then_some(RuleRef::Allocation(rule));
        self.unallocated.push(Unallocated {
            cell,
            reason,
            rule,
            detail: detail.clone(),
            amount,
        });
    }
}

/// The targets of a driver rule for one source or one matching value.
struct Weights {
    targets: Vec<u32>,
    values: Vec<Decimal>,
    total: Decimal,
    missing: Vec<u32>,
    failure: Option<(Reason, Arc<str>)>,
}

/// An allocation rule valid in the period, with its objects resolved to indices.
struct Prepared<'a> {
    index: u32,
    rule: &'a AllocationRule,
    tier: usize,
    sources: BTreeSet<u32>,
    targets: Vec<u32>,
    table: Option<&'a MetricTable>,
    pair: bool,
    /// For a pair metric, the second objects that have a value from some source.
    measured: BTreeSet<&'a str>,
    /// Position of the matching or followed dimension in the cell keys.
    dimension: Option<usize>,
}

struct Context<'a> {
    model: &'a Model,
    names: Vec<BTreeMap<String, &'a CostObject>>,
    object_index: HashMap<&'a str, u32>,
    dictionaries: Vec<Dictionary>,
    carried: Vec<Id>,
}

/// Calculates one version and period, optionally under a scenario.
///
/// Refuses, with nothing calculated, a loop between peers or a currency without a rate.
/// Everything else that cannot be divided is unallocated with its reason.
pub fn run(state: &State, key: &RunKey) -> Result<Run, Error> {
    if !state.versions.iter().any(|v| v.id == key.version) {
        return Err(Error::NotFound(format!("version \"{}\"", key.version)));
    }
    let changed;
    let (state, scales) = match &key.scenario {
        None => (state, vec![]),
        Some(id) => {
            let (next, scales) = state.with_scenario(id, key.period)?;
            changed = next;
            if !changed
                .scenarios
                .iter()
                .any(|s| s.id == *id && s.version == key.version)
            {
                return Err(Error::invalid(format!(
                    "scenario \"{id}\" is not over version \"{}\"",
                    key.version
                )));
            }
            (&changed, scales)
        }
    };
    let shared_model = state.model_for(&key.version, key.period).clone();
    let model: &Model = &shared_model;
    if model.tiers.is_empty() {
        return Err(Error::invalid("the model has no tiers"));
    }

    // Objects that can hold cost, ordered by tier and id so that every tie is stable.
    let parents = model.parents();
    let mut objects: Vec<RunObject> = model
        .objects
        .values()
        .filter(|o| !parents.contains(o.id.as_str()))
        .filter_map(|o| {
            let tier = model.tier_index(&o.tier)?;
            Some(RunObject {
                id: o.id.clone(),
                tier,
                pass_through: o.pass_through,
                rank: 0,
            })
        })
        .collect();
    objects.sort_by(|a, b| (a.tier, &a.id).cmp(&(b.tier, &b.id)));

    let rules: Vec<(u32, &AllocationRule)> = (0u32..)
        .zip(&model.allocation_rules)
        .filter(|(_, r)| r.valid.covers(key.period))
        .collect();
    let carried: Vec<Id> = rules
        .iter()
        .filter_map(|(_, rule)| match &rule.method {
            Method::Follow { dimension } => Some(dimension),
            Method::Driver { matching, .. } => matching.as_ref(),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .cloned()
        .collect();

    let mut cx = Context {
        model,
        names: model
            .tiers
            .iter()
            .map(|t| model.names_in_tier(&t.id))
            .collect(),
        object_index: (0u32..)
            .zip(&objects)
            .filter_map(|(at, o)| Some((model.objects.get_key_value(&o.id)?.0.as_str(), at)))
            .collect(),
        dictionaries: carried.iter().map(|_| Dictionary::new()).collect(),
        carried,
    };
    let count = objects.len();
    let mut b = Builder {
        tiers: model.tiers.len(),
        objects,
        cells: vec![],
        keys: vec![],
        index: (0..count).map(|_| Default::default()).collect(),
        by_object: vec![vec![]; count],
        flows: vec![],
        unallocated: vec![],
        warnings: vec![],
        warned: HashSet::new(),
        keeps: vec![],
    };
    let prepared: Vec<Prepared> = rules
        .iter()
        .map(|(index, rule)| prepare(*index, rule, state, key, &cx, &b))
        .collect();
    b.keeps = kept_dimensions(&prepared, cx.carried.len(), &b.objects);

    let batches = assign(state, key, &scales, &mut cx, &mut b)?;
    let ledger_total = b.cells.iter().map(|c| c.from_lines).sum();
    let mut order = 0u32;
    for tier in 0..b.tiers {
        let here: Vec<&Prepared> = prepared.iter().filter(|p| p.tier == tier).collect();
        for object in peer_order(tier, &here, &mut cx, &b)? {
            b.objects[object as usize].rank = order;
            order += 1;
            allocate(object, &here, &mut cx, &mut b)?;
        }
    }

    let mut inbound_start = vec![0u32; b.cells.len() + 1];
    for flow in &b.flows {
        inbound_start[flow.to as usize + 1] += 1;
    }
    for i in 1..inbound_start.len() {
        inbound_start[i] += inbound_start[i - 1];
    }
    let mut next = inbound_start.clone();
    let mut inbound = vec![0u32; b.flows.len()];
    for (i, flow) in b.flows.iter().enumerate() {
        let slot = &mut next[flow.to as usize];
        inbound[*slot as usize] = i as u32;
        *slot += 1;
    }
    Ok(Run {
        key: key.clone(),
        ledger_total,
        objects: b.objects,
        cells: b.cells,
        flows: b.flows,
        unallocated: b.unallocated,
        warnings: b.warnings,
        batches,
        inbound_start,
        inbound,
        model: shared_model,
    })
}

/// Places every ledger line of the version and period.
fn assign(
    state: &State,
    key: &RunKey,
    scales: &[(Condition, Decimal)],
    cx: &mut Context,
    b: &mut Builder,
) -> Result<Vec<RunBatch>, Error> {
    #[derive(Clone, Copy)]
    enum Hit {
        Object(u32),
        /// Position in `stops`.
        Stop(u32),
        Pass,
    }
    let model = cx.model;
    let mut batches: Vec<&Arc<Batch>> = state
        .batches
        .iter()
        .filter(|x| x.version == key.version && x.period == key.period)
        .collect();
    // By id, so that the order of imports never decides who gets a leftover unit.
    batches.sort_by(|a, b| a.id.cmp(&b.id));

    let mut missing = BTreeSet::new();
    for batch in &batches {
        for code in batch
            .lines
            .currencies
            .codes()
            .iter()
            .collect::<BTreeSet<_>>()
        {
            let currency = &batch.lines.currencies.values()[*code as usize];
            if !currency.is_empty()
                && *currency != model.settings.currency
                && !state.rates.contains_key(&rate_key(key, currency))
            {
                missing.insert(format!("{currency} in {} {}", key.version, key.period));
            }
        }
    }
    if !missing.is_empty() {
        return Err(Error::MissingRate(missing.into_iter().collect()));
    }

    let rules: Vec<(u32, &AssignmentRule)> = (0u32..)
        .zip(&model.assignment_rules)
        .filter(|(_, r)| r.valid.covers(key.period))
        .collect();
    // Reasons for stopping at the ledger, and the cell of each by sign.
    let mut stops: Vec<(Reason, Option<RuleRef>, Arc<str>)> =
        vec![(Reason::NoMatch, None, Arc::from(""))];
    let mut stop_index: HashMap<(u32, String), u32> = HashMap::new();
    let mut stop_cells: Vec<[u32; 2]> = vec![[NONE; 2]];

    let mut out = Vec::with_capacity(batches.len());
    for batch in batches {
        let lines = &batch.lines;
        // Every test is decided once per distinct value, then looked up per line.
        let tests = |condition: &Condition| -> Vec<(Option<&Column>, Vec<bool>)> {
            condition
                .0
                .iter()
                .map(|clause| match lines.dimensions.get(&clause.dimension) {
                    Some(c) => (
                        Some(c),
                        c.values().iter().map(|v| clause.test.holds(v)).collect(),
                    ),
                    None => (None, vec![clause.test.holds("")]),
                })
                .collect()
        };
        let holds = |tests: &[(Option<&Column>, Vec<bool>)], line: usize| {
            tests
                .iter()
                .all(|(column, ok)| ok[column.map_or(0, |c| c.codes()[line] as usize)])
        };
        let compiled: Vec<_> = rules
            .iter()
            .map(|(index, rule)| {
                let mut stop = |reason, detail: &str| {
                    let at = *stop_index.entry((*index, fold(detail))).or_insert_with(|| {
                        let rule = Some(RuleRef::Assignment(*index));
                        stops.push((reason, rule, Arc::from(detail)));
                        stop_cells.push([NONE; 2]);
                        stops.len() as u32 - 1
                    });
                    Hit::Stop(at)
                };
                let (column, hits) = match &rule.to {
                    Placement::Object(id) => {
                        (None, vec![Hit::Object(cx.object_index[id.as_str()])])
                    }
                    Placement::Exclude => (None, vec![stop(Reason::Excluded, "")]),
                    Placement::Follow(dimension) => match lines.dimensions.get(dimension) {
                        None => (None, vec![Hit::Pass]),
                        Some(column) => {
                            let hits = column
                                .values()
                                .iter()
                                .map(|v| match cx.names[0].get(&fold(v)) {
                                    _ if fold(v).is_empty() => Hit::Pass,
                                    Some(o) => Hit::Object(cx.object_index[o.id.as_str()]),
                                    None => stop(Reason::UnknownValue, v),
                                })
                                .collect();
                            (Some(column), hits)
                        }
                    },
                };
                (tests(&rule.when), column, hits)
            })
            .collect();
        let scales: Vec<_> = scales
            .iter()
            .map(|(when, pct)| (tests(when), *pct))
            .collect();
        let rates: Vec<Decimal> = lines
            .currencies
            .values()
            .iter()
            .map(|c| {
                let own = c.is_empty() || *c == model.settings.currency;
                let rate = state.rates.get(&rate_key(key, c));
                if own {
                    Decimal::ONE
                } else {
                    rate.copied().unwrap_or(Decimal::ZERO)
                }
            })
            .collect();
        let converts = !scales.is_empty() || rates.iter().any(|r| *r != Decimal::ONE);
        let columns: Vec<Option<(&Column, Vec<u32>)>> = cx
            .carried
            .iter()
            .zip(&mut cx.dictionaries)
            .map(|(id, dictionary)| {
                let column = lines.dimensions.get(id)?;
                Some((
                    column,
                    column.values().iter().map(|v| dictionary.code(v)).collect(),
                ))
            })
            .collect();

        let mut cells = Vec::with_capacity(lines.len());
        let mut converted = converts.then(|| Vec::with_capacity(lines.len()));
        let mut cell_key = vec![0u32; columns.len()];
        for line in 0..lines.len() {
            let mut amount = lines.amounts[line];
            if let Some(converted) = &mut converted {
                let rate = rates[lines.currencies.codes()[line] as usize];
                amount = amount.times(rate).ok_or(Error::Overflow)?;
                for (tests, percent) in &scales {
                    if holds(tests, line) {
                        let factor = Decimal::HUNDRED + *percent;
                        amount = amount
                            .mul_div(factor, Decimal::HUNDRED)
                            .ok_or(Error::Overflow)?;
                    }
                }
                converted.push(amount);
            }
            // Bounds every sum the engine makes, so that adding cannot overflow.
            if amount.abs() > Decimal::MAX_INPUT {
                return Err(Error::Overflow);
            }
            let hit = compiled
                .iter()
                .filter(|(tests, ..)| holds(tests, line))
                .map(|(_, column, hits)| hits[column.map_or(0, |c| c.codes()[line] as usize)])
                .find(|hit| !matches!(hit, Hit::Pass))
                .unwrap_or(Hit::Stop(0));
            let negative = amount.is_negative();
            let cell = match hit {
                Hit::Object(object) => {
                    let keeps = &b.keeps[object as usize];
                    for ((slot, column), keep) in cell_key.iter_mut().zip(&columns).zip(keeps) {
                        *slot = column
                            .as_ref()
                            .filter(|_| *keep)
                            .map_or(0, |(c, codes)| codes[c.codes()[line] as usize]);
                    }
                    b.cell(object, &cell_key, negative)
                }
                Hit::Stop(at) => {
                    let slot = &mut stop_cells[at as usize][usize::from(negative)];
                    if *slot == NONE {
                        *slot = b.new_cell(Place::Ledger, &[], negative);
                    }
                    *slot
                }
                Hit::Pass => unreachable!("filtered above"),
            };
            let held = &mut b.cells[cell as usize];
            held.from_lines += amount;
            held.from_before += amount;
            cells.push(cell);
        }
        out.push(RunBatch {
            batch: batch.clone(),
            cells,
            converted,
        });
    }
    for ((reason, rule, detail), cells) in stops.into_iter().zip(stop_cells) {
        for cell in cells.into_iter().filter(|c| *c != NONE) {
            let amount = b.cells[cell as usize].from_lines;
            b.unallocated.push(Unallocated {
                cell,
                reason,
                rule,
                detail: detail.clone(),
                amount,
            });
        }
    }
    Ok(out)
}

fn rate_key(key: &RunKey, currency: &str) -> RateKey {
    RateKey {
        version: key.version.clone(),
        period: key.period,
        currency: currency.to_string(),
    }
}

fn prepare<'a>(
    index: u32,
    rule: &'a AllocationRule,
    state: &'a State,
    key: &RunKey,
    cx: &Context<'a>,
    b: &Builder,
) -> Prepared<'a> {
    let model = cx.model;
    let tier = model.tier_index(&rule.tier).expect("validated");
    let resolve = |tier: usize, selection: &Selection| -> Vec<u32> {
        let mut found: Vec<u32> = model
            .select(&model.tiers[tier].id, selection)
            .into_iter()
            .map(|o| cx.object_index[o.id.as_str()])
            .collect();
        found.sort_unstable();
        found
    };
    let target_tier = tier + usize::from(rule.reach == Reach::NextTier);
    let position = |d: &Id| cx.carried.iter().position(|c| c == d);
    let (targets, table, pair, dimension) = match &rule.method {
        Method::Driver {
            metric,
            targets,
            matching,
        } => {
            let metric_key = MetricKey {
                metric: metric.clone(),
                version: key.version.clone(),
                period: key.period,
            };
            let pair = model.metrics.iter().any(|m| m.id == *metric && m.pair);
            let table = state.metrics.get(&metric_key).map(|t| &**t);
            (
                resolve(target_tier, targets),
                table,
                pair,
                matching.as_ref().and_then(position),
            )
        }
        Method::Follow { dimension } => (vec![], None, false, position(dimension)),
        _ => (vec![], None, false, None),
    };
    debug_assert!(target_tier < b.tiers);
    let measured = table
        .iter()
        .flat_map(|t| t.keys())
        .filter_map(|(_, to)| to.as_deref())
        .collect();
    Prepared {
        index,
        rule,
        tier,
        sources: resolve(tier, &rule.sources).into_iter().collect(),
        targets,
        table,
        pair,
        measured,
        dimension,
    }
}

/// Which carried dimensions each object's cost must keep apart: those that a rule of the object
/// reads, or a rule further on, or one of a peer that it may charge.
///
/// This is what bounds the number of cells (ADR 0002).
fn kept_dimensions(rules: &[Prepared], carried: usize, objects: &[RunObject]) -> Vec<Vec<bool>> {
    let charges_peers: BTreeSet<u32> = rules
        .iter()
        .filter(|p| p.rule.reach == Reach::Peers)
        .flat_map(|p| p.sources.iter().copied())
        .collect();
    let mut keeps = vec![vec![false; carried]; objects.len()];
    for p in rules {
        let Some(at) = p.dimension else { continue };
        for (object, keeps) in (0u32..).zip(&mut keeps) {
            let tier = objects[object as usize].tier;
            let reads = p.sources.contains(&object) || charges_peers.contains(&object);
            keeps[at] |= tier < p.tier || (tier == p.tier && reads);
        }
    }
    keeps
}

/// The value that ties a source object to its matching targets, if the object states one.
fn own_value(p: &Prepared, object: u32, cx: &mut Context, b: &Builder) -> Option<u32> {
    let at = p.dimension?;
    let id = &b.objects[object as usize].id;
    let value = cx.model.objects[id].dimensions.get(&cx.carried[at])?;
    Some(cx.dictionaries[at].code(value)).filter(|c| *c != 0)
}

/// Driver values of the targets of `source`, limited to those that share `matching`.
fn weigh(
    p: &Prepared,
    source: u32,
    matching: Option<u32>,
    cx: &mut Context,
    b: &Builder,
) -> Weights {
    let mut w = Weights {
        targets: vec![],
        values: vec![],
        total: Decimal::ZERO,
        missing: vec![],
        failure: None,
    };
    let mut negative = Vec::new();
    let mut any = false;
    // An object never charges itself.
    for &target in p.targets.iter().filter(|t| **t != source) {
        let id = &b.objects[target as usize].id;
        let value = p.table.and_then(|t| {
            let key = if p.pair {
                (b.objects[source as usize].id.clone(), Some(id.clone()))
            } else {
                (id.clone(), None)
            };
            t.get(&key).copied()
        });
        // One negative value spoils the driver for everything the rule claimed.
        if value.is_some_and(Decimal::is_negative) {
            negative.push(id.as_str());
        }
        if let Some(wanted) = matching
            && (wanted == 0 || own_value(p, target, cx, b) != Some(wanted))
        {
            continue;
        }
        any = true;
        match value {
            // Timesheets list the pairs that exist. A pair is worth a warning only if nothing at
            // all is known about its target.
            None if p.measured.contains(id.as_str()) => {}
            None => w.missing.push(target),
            Some(v) if v.is_zero() => {}
            Some(v) if !v.is_negative() => {
                w.targets.push(target);
                w.values.push(v);
                w.total += v;
            }
            Some(_) => {}
        }
    }
    let value_text = matching.map_or(String::new(), |code| {
        cx.dictionaries[p.dimension.expect("matching has a dimension")].values[code as usize]
            .clone()
    });
    w.failure = if !negative.is_empty() {
        Some((Reason::NegativeDriver, negative.join(", ").into()))
    } else if !any {
        Some((Reason::NoTarget, value_text.into()))
    } else if w.targets.is_empty() {
        Some((Reason::MissingDriver, value_text.into()))
    } else {
        None
    };
    w
}

/// The order in which the objects of a tier can be calculated: after all peers that charge them.
fn peer_order(
    tier: usize,
    rules: &[&Prepared],
    cx: &mut Context,
    b: &Builder,
) -> Result<Vec<u32>, Error> {
    let members: Vec<u32> = (0..b.objects.len() as u32)
        .filter(|i| b.objects[*i as usize].tier == tier)
        .collect();
    let mut edges: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for p in rules.iter().filter(|p| p.rule.reach == Reach::Peers) {
        for &source in &p.sources {
            let targets: Vec<u32> = match &p.rule.method {
                Method::Driver { .. } => {
                    // Without a value of its own the source may reach any target.
                    let own = own_value(p, source, cx, b);
                    let mut w = weigh(p, source, own, cx, b);
                    if p.dimension.is_some() {
                        w.targets.retain(|t| own_value(p, *t, cx, b).is_some());
                    }
                    if w.failure.is_some() {
                        vec![]
                    } else {
                        w.targets
                    }
                }
                Method::Shares(portions)
                    if portions.iter().map(|x| x.value).sum::<Decimal>() > Decimal::HUNDRED =>
                {
                    vec![]
                }
                Method::Shares(portions) | Method::Amounts(portions) => portions
                    .iter()
                    .filter(|x| !x.value.is_zero())
                    .map(|x| cx.object_index[x.object.as_str()])
                    .collect(),
                Method::Follow { .. } | Method::Hold { .. } => vec![],
            };
            edges.entry(source).or_default().extend(targets);
        }
    }
    if edges.is_empty() {
        return Ok(members);
    }
    let mut waiting: BTreeMap<u32, usize> = members.iter().map(|m| (*m, 0)).collect();
    for target in edges.values().flatten() {
        *waiting.get_mut(target).expect("peers share a tier") += 1;
    }
    let mut ready: BTreeSet<u32> = members
        .iter()
        .copied()
        .filter(|m| waiting[m] == 0)
        .collect();
    let mut order = Vec::with_capacity(members.len());
    while let Some(object) = ready.pop_first() {
        order.push(object);
        waiting.remove(&object);
        for target in edges.get(&object).into_iter().flatten() {
            let count = waiting.get_mut(target).expect("still waiting");
            *count -= 1;
            if *count == 0 {
                ready.insert(*target);
            }
        }
    }
    if waiting.is_empty() {
        return Ok(order);
    }
    // Everything left waits for something left, so walking back from any of them finds the loop.
    let mut path = vec![*waiting.keys().next().expect("not empty")];
    loop {
        let at = path[path.len() - 1];
        let before = waiting
            .keys()
            .copied()
            .find(|s| edges.get(s).is_some_and(|t| t.contains(&at)))
            .expect("a waiting object has a waiting source");
        if let Some(start) = path.iter().position(|p| *p == before) {
            let mut cycle: Vec<u32> = path[start..].to_vec();
            cycle.push(before);
            cycle.reverse();
            let name = |o: u32| {
                let id = &b.objects[o as usize].id;
                cx.model.objects[id].name.clone()
            };
            return Err(Error::Loop(cycle.into_iter().map(name).collect()));
        }
        path.push(before);
    }
}

/// Runs the rules of one object, in order, each on what the earlier ones did not claim.
fn allocate(
    object: u32,
    rules: &[&Prepared],
    cx: &mut Context,
    b: &mut Builder,
) -> Result<(), Error> {
    let tier = b.objects[object as usize].tier;
    let last = tier + 1 == b.tiers;
    let nothing: Arc<str> = Arc::from("");
    let mut left: Vec<(u32, Decimal)> = b.by_object[object as usize]
        .iter()
        .map(|c| (*c, b.cells[*c as usize].arrived()))
        .collect();

    let give = |b: &mut Builder, p: &Prepared, from: u32, to: u32, amount: Decimal, w, total| {
        if amount.is_zero() {
            return;
        }
        let peers = b.objects[to as usize].tier == tier;
        let key: Vec<u32> = b.keys[from as usize]
            .iter()
            .zip(&b.keeps[to as usize])
            .map(|(code, keep)| if *keep { *code } else { 0 })
            .collect();
        let cell = b.cell(to, &key, amount.is_negative());
        let held = &mut b.cells[cell as usize];
        if peers {
            held.from_peers += amount;
        } else {
            held.from_before += amount;
        }
        b.flows.push(Flow {
            from,
            to: cell,
            rule: p.index,
            amount,
            weight: w,
            weight_total: total,
        });
    };
    // In the last tier cost has arrived: a rule that fails there leaves it in place.
    let stop = |b: &mut Builder, p: &Prepared, cell, reason, detail: &Arc<str>, amount| {
        if !last {
            b.stop(cell, reason, p.index, detail, amount);
        } else if b.warned.insert((p.index, object, reason, detail.clone())) {
            b.warnings.push(Warning {
                rule: p.index,
                object: Some(object),
                reason,
                missing: vec![],
                detail: detail.to_string(),
            });
        }
    };

    let room = |b: &Builder, p: &Prepared, more: usize| {
        if b.flows.len().saturating_add(more) > MAX_FLOWS {
            return Err(Error::TooDetailed {
                rule: p.rule.name.clone(),
            });
        }
        Ok(())
    };

    for p in rules.iter().filter(|p| p.sources.contains(&object)) {
        left.retain(|(_, amount)| !amount.is_zero());
        if let Method::Shares(list) | Method::Amounts(list) = &p.rule.method {
            room(b, p, left.len().saturating_mul(list.len()))?;
        }
        match &p.rule.method {
            Method::Follow { .. } => {
                let at = p.dimension.expect("a followed dimension is carried");
                left.retain(|(cell, amount)| {
                    let code = b.keys[*cell as usize][at];
                    if code == 0 {
                        return true;
                    }
                    let value = cx.dictionaries[at].values[code as usize].as_str();
                    match cx.names[tier + 1].get(&fold(value)) {
                        Some(target) => {
                            let to = cx.object_index[target.id.as_str()];
                            give(b, p, *cell, to, *amount, Decimal::ONE, Decimal::ONE);
                        }
                        None => {
                            stop(
                                b,
                                p,
                                *cell,
                                Reason::UnknownValue,
                                &Arc::from(value),
                                *amount,
                            );
                        }
                    }
                    false
                });
            }
            Method::Driver { .. } => {
                let own = own_value(p, object, cx, b);
                let mut known: HashMap<Option<u32>, Rc<Weights>> = HashMap::new();
                for (cell, amount) in std::mem::take(&mut left) {
                    let matching = p
                        .dimension
                        .map(|at| own.unwrap_or(b.keys[cell as usize][at]));
                    let w = match known.get(&matching) {
                        Some(w) => w.clone(),
                        None => {
                            let w = Rc::new(weigh(p, object, matching, cx, b));
                            if w.failure.is_none() && !w.missing.is_empty() {
                                warn_missing(b, p, object, &w.missing);
                            }
                            known.insert(matching, w.clone());
                            w
                        }
                    };
                    if let Some((reason, detail)) = &w.failure {
                        stop(b, p, cell, *reason, detail, amount);
                        continue;
                    }
                    room(b, p, w.targets.len())?;
                    let parts = apportion(amount, &w.values).ok_or(Error::Overflow)?;
                    for ((to, weight), part) in w.targets.iter().zip(&w.values).zip(parts) {
                        give(b, p, cell, *to, part, *weight, w.total);
                    }
                }
            }
            Method::Shares(portions) => {
                let claimed: Decimal = portions.iter().map(|x| x.value).sum();
                if claimed > Decimal::HUNDRED {
                    let detail: Arc<str> = format!("{claimed}%").into();
                    for (cell, amount) in std::mem::take(&mut left) {
                        stop(b, p, cell, Reason::AboveAvailable, &detail, amount);
                    }
                    continue;
                }
                let mut weights: Vec<Decimal> = portions.iter().map(|x| x.value).collect();
                weights.push(Decimal::HUNDRED - claimed);
                for (cell, amount) in &mut left {
                    let mut parts = apportion(*amount, &weights).ok_or(Error::Overflow)?;
                    let rest = parts.pop().expect("one part per weight");
                    for (portion, part) in portions.iter().zip(parts) {
                        let to = cx.object_index[portion.object.as_str()];
                        give(b, p, *cell, to, part, portion.value, Decimal::HUNDRED);
                    }
                    *amount = rest;
                }
            }
            Method::Amounts(portions) => {
                let claimed: Decimal = portions.iter().map(|x| x.value).sum();
                let available: Decimal = left.iter().map(|(_, a)| *a).sum();
                if claimed.is_zero() {
                    continue;
                }
                // Every earlier move may have rounded one unit away. That is no reason to refuse
                // an amount that is meant to take the whole balance.
                let rounding = Decimal::from_raw(b.flows.len() as i128);
                let short = claimed - available;
                let mut amounts: Vec<Decimal> = portions.iter().map(|x| x.value).collect();
                if short > Decimal::ZERO && short <= rounding && available > Decimal::ZERO {
                    amounts = apportion(available, &amounts).ok_or(Error::Overflow)?;
                } else if short > Decimal::ZERO {
                    let detail: Arc<str> = format!("{claimed} of {available}").into();
                    b.warnings.push(Warning {
                        rule: p.index,
                        object: Some(object),
                        reason: Reason::AboveAvailable,
                        missing: vec![],
                        detail: detail.to_string(),
                    });
                    for (cell, amount) in std::mem::take(&mut left) {
                        if !last {
                            b.stop(cell, Reason::AboveAvailable, p.index, &detail, amount);
                        }
                    }
                    continue;
                }
                for (portion, wanted) in portions.iter().zip(amounts) {
                    if wanted.is_zero() {
                        continue;
                    }
                    let to = cx.object_index[portion.object.as_str()];
                    for (at, part) in take_fixed(&left, wanted)? {
                        let (cell, amount) = &mut left[at];
                        *amount -= part;
                        give(b, p, *cell, to, part, portion.value, available);
                    }
                }
            }
            Method::Hold { percent } => {
                let weights = [*percent, Decimal::HUNDRED - *percent];
                for (cell, amount) in &mut left {
                    let parts = apportion(*amount, &weights).ok_or(Error::Overflow)?;
                    stop(b, p, *cell, Reason::HeldBack, &nothing, parts[0]);
                    *amount = parts[1];
                }
            }
        }
    }
    if !last {
        for (cell, amount) in left {
            b.stop(cell, Reason::NoRule, NONE, &nothing, amount);
        }
    }
    Ok(())
}

fn warn_missing(b: &mut Builder, p: &Prepared, object: u32, missing: &[u32]) {
    // A plain metric misses the same values for every source: say it once per rule.
    let object = p.pair.then_some(object);
    let same = b.warnings.iter_mut().find(|w| {
        w.rule == p.index
            && w.object == object
            && w.reason == Reason::MissingDriver
            && w.detail.is_empty()
    });
    match same {
        Some(w) => {
            for id in missing {
                if let Err(at) = w.missing.binary_search(id) {
                    w.missing.insert(at, *id);
                }
            }
        }
        None => b.warnings.push(Warning {
            rule: p.index,
            object,
            reason: Reason::MissingDriver,
            missing: missing.to_vec(),
            detail: String::new(),
        }),
    }
}

/// Takes exactly `wanted`, which is positive and at most the balance, evenly from charges and
/// credits. Returns positions in `left` and signed parts.
fn take_fixed(left: &[(u32, Decimal)], wanted: Decimal) -> Result<Vec<(usize, Decimal)>, Error> {
    let side = |negative: bool| -> (Vec<usize>, Vec<Decimal>, Decimal) {
        let at: Vec<usize> = (0..left.len())
            .filter(|i| !left[*i].1.is_zero() && left[*i].1.is_negative() == negative)
            .collect();
        let sizes: Vec<Decimal> = at.iter().map(|i| left[*i].1.abs()).collect();
        let total = sizes.iter().copied().sum();
        (at, sizes, total)
    };
    let (charges, charge_sizes, charged) = side(false);
    let (credits, credit_sizes, credited) = side(true);
    let balance = charged - credited;
    let from_credits = if credited.is_zero() {
        Decimal::ZERO
    } else {
        let parts = apportion(credited, &[wanted, balance - wanted]).ok_or(Error::Overflow)?;
        parts[0]
    };
    let mut out = Vec::new();
    for (at, sizes, amount) in [
        (charges, charge_sizes, wanted + from_credits),
        (credits, credit_sizes, -from_credits),
    ] {
        if !amount.is_zero() {
            out.extend(
                at.into_iter()
                    .zip(apportion(amount, &sizes).ok_or(Error::Overflow)?),
            );
        }
    }
    Ok(out)
}
