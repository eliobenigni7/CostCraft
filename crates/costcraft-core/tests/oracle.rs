//! The engine against an independent, deliberately naive reading of the documents.
//!
//! The oracle allocates every ledger line on its own, one tier at a time, with exact fractions. It
//! was written from `GLOSSARY.md`, the ADRs and issue #8 before the engine was read, and shares
//! only the data types with it.
//!
//! Tolerance. The engine keeps whole units of 10⁻¹². A division gives each part its floor or one
//! unit more, so a move is wrong by less than one unit of its own, plus what it inherits times a
//! share of at most one. The error of any figure is thus below the number of roundings upstream of
//! it, bounded here by two for each line (scale, exchange rate), move and stop of the run: a rule
//! may first separate its claim and then divide it. Only a fixed amount can magnify an error,
//! because it divides by the net balance: by at most 1 + gross / net, which the oracle multiplies
//! up. No other allowance is made.

mod common;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use common::{object, period};
use costcraft_core::*;

// ---------------------------------------------------------------------------------------------
// Exact fractions
// ---------------------------------------------------------------------------------------------

/// Little-endian limbs without leading zeros.
type Big = Vec<u64>;

fn big(mut value: u128) -> Big {
    let mut out = vec![];
    while value > 0 {
        out.push(value as u64);
        value >>= 64;
    }
    out
}

fn trim(mut a: Big) -> Big {
    while a.last() == Some(&0) {
        a.pop();
    }
    a
}

fn big_cmp(a: &Big, b: &Big) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn big_add(a: &Big, b: &Big) -> Big {
    let mut out = vec![];
    let mut carry = 0u128;
    for i in 0..a.len().max(b.len()) {
        carry += u128::from(*a.get(i).unwrap_or(&0)) + u128::from(*b.get(i).unwrap_or(&0));
        out.push(carry as u64);
        carry >>= 64;
    }
    out.push(carry as u64);
    trim(out)
}

/// `a` must not be smaller than `b`.
fn big_sub(a: &Big, b: &Big) -> Big {
    let mut borrow = 0i128;
    let out = (0..a.len())
        .map(|i| {
            let v = i128::from(a[i]) - i128::from(*b.get(i).unwrap_or(&0)) + borrow;
            borrow = v >> 64;
            v as u64
        })
        .collect();
    assert_eq!(borrow, 0);
    trim(out)
}

fn big_mul(a: &Big, b: &Big) -> Big {
    let mut out = vec![0u64; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut carry = 0u128;
        for (j, y) in b.iter().enumerate() {
            carry += u128::from(out[i + j]) + u128::from(*x) * u128::from(*y);
            out[i + j] = carry as u64;
            carry >>= 64;
        }
        out[i + b.len()] = carry as u64;
    }
    trim(out)
}

fn shift_right(a: &Big, by: u32) -> Big {
    let (limbs, bits) = ((by / 64) as usize, by % 64);
    let out = (limbs..a.len())
        .map(|i| {
            let high = *a.get(i + 1).unwrap_or(&0);
            if bits == 0 {
                a[i]
            } else {
                a[i] >> bits | high << (64 - bits)
            }
        })
        .collect();
    trim(out)
}

fn zeros(a: &Big) -> u32 {
    let at = a.iter().position(|x| *x != 0).unwrap();
    at as u32 * 64 + a[at].trailing_zeros()
}

/// Quotient and remainder, one bit at a time.
fn big_div(a: &Big, b: &Big) -> (Big, Big) {
    let mut quotient = vec![0u64; a.len()];
    let mut rest: Big = vec![];
    for bit in (0..a.len() * 64).rev() {
        let mut carry = a[bit / 64] >> (bit % 64) & 1;
        for limb in &mut rest {
            (*limb, carry) = (*limb << 1 | carry, *limb >> 63);
        }
        if carry > 0 {
            rest.push(carry);
        }
        if big_cmp(&rest, b) != Ordering::Less {
            rest = big_sub(&rest, b);
            quotient[bit / 64] |= 1 << (bit % 64);
        }
    }
    (trim(quotient), rest)
}

fn gcd(a: &Big, b: &Big) -> Big {
    let (mut a, mut b) = (a.clone(), b.clone());
    let twos = zeros(&a).min(zeros(&b));
    a = shift_right(&a, zeros(&a));
    b = shift_right(&b, zeros(&b));
    loop {
        match big_cmp(&a, &b) {
            Ordering::Equal => break,
            Ordering::Less => std::mem::swap(&mut a, &mut b),
            Ordering::Greater => {}
        }
        a = big_sub(&a, &b);
        a = shift_right(&a, zeros(&a));
    }
    for _ in 0..twos {
        a = big_add(&a, &a);
    }
    a
}

/// An exact fraction, in units of 10⁻¹² when it is an amount.
#[derive(Clone, Debug)]
struct Frac {
    negative: bool,
    top: Big,
    bottom: Big,
}

impl Frac {
    fn zero() -> Self {
        Self::new(false, vec![], vec![1])
    }

    fn new(negative: bool, top: Big, bottom: Big) -> Self {
        assert!(!bottom.is_empty());
        if top.is_empty() {
            return Self {
                negative: false,
                top,
                bottom: vec![1],
            };
        }
        let common = gcd(&top, &bottom);
        if common == [1] {
            return Self {
                negative,
                top,
                bottom,
            };
        }
        Self {
            negative,
            top: big_div(&top, &common).0,
            bottom: big_div(&bottom, &common).0,
        }
    }

    fn of(value: Decimal) -> Self {
        let raw = value.raw();
        Self::new(raw < 0, big(raw.unsigned_abs()), vec![1])
    }

    fn is_zero(&self) -> bool {
        self.top.is_empty()
    }

    fn plus(&self, other: &Self) -> Self {
        let (a, b) = (
            big_mul(&self.top, &other.bottom),
            big_mul(&other.top, &self.bottom),
        );
        let bottom = big_mul(&self.bottom, &other.bottom);
        if self.negative == other.negative {
            return Self::new(self.negative, big_add(&a, &b), bottom);
        }
        match big_cmp(&a, &b) {
            Ordering::Less => Self::new(other.negative, big_sub(&b, &a), bottom),
            _ => Self::new(self.negative, big_sub(&a, &b), bottom),
        }
    }

    fn minus(&self, other: &Self) -> Self {
        let mut other = other.clone();
        other.negative = !other.negative && !other.is_zero();
        self.plus(&other)
    }

    fn times(&self, other: &Self) -> Self {
        Self::new(
            self.negative != other.negative,
            big_mul(&self.top, &other.top),
            big_mul(&self.bottom, &other.bottom),
        )
    }

    fn over(&self, other: &Self) -> Self {
        assert!(!other.is_zero());
        self.times(&Self {
            negative: other.negative,
            top: other.bottom.clone(),
            bottom: other.top.clone(),
        })
    }

    /// Close enough to compare with a tolerance; exact zero stays zero.
    fn to_f64(&self) -> f64 {
        let part = |a: &Big| {
            let top = a.len().saturating_sub(3);
            let value = a[top..].iter().rev().fold(0.0, |v, limb| {
                v * 18_446_744_073_709_551_616.0 + *limb as f64
            });
            (value, top as i32 * 64)
        };
        let ((a, up), (b, down)) = (part(&self.top), part(&self.bottom));
        let size = a / b * 2f64.powi((up - down).clamp(-1000, 1000));
        if self.negative { -size } else { size }
    }

    fn sum<'a>(all: impl Iterator<Item = &'a Frac>) -> Frac {
        all.fold(Frac::zero(), |a, b| a.plus(b))
    }
}

// ---------------------------------------------------------------------------------------------
// The oracle
// ---------------------------------------------------------------------------------------------

/// Import id and line.
type LineId = (Id, usize);
/// What each ledger line contributes to something.
type Parts = BTreeMap<LineId, Frac>;

fn give(to: &mut Parts, line: &LineId, amount: &Frac) {
    if !amount.is_zero() {
        let slot = to.entry(line.clone()).or_insert_with(Frac::zero);
        *slot = slot.plus(amount);
    }
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Loop,
    Rate,
}

#[derive(Default)]
struct Expected {
    ledger: Parts,
    before: BTreeMap<Id, Parts>,
    peers: BTreeMap<Id, Parts>,
    moves: BTreeMap<(Id, Id), Parts>,
    /// By object, reason and rule.
    stops: BTreeMap<(Option<Id>, Reason, Option<Id>), Parts>,
    /// Rule, source for pairs, target without a value.
    missing: BTreeSet<(Id, Option<Id>, Id)>,
    /// Those that concern more than a few units of 10⁻¹², which rounding cannot have removed.
    surely_missing: BTreeSet<(Id, Option<Id>, Id)>,
    /// Rule, source and reason of what failed without stopping cost: in the last tier, where cost
    /// has already arrived, and for every refused fixed amount, even on an object that holds
    /// nothing. The documents are silent on both; this is the behaviour found.
    noted: BTreeSet<(Id, Id, Reason)>,
    /// Those that concern more than a few units of 10⁻¹².
    surely_noted: BTreeSet<(Id, Id, Reason)>,
    /// How much a rounding error can grow through fixed amounts.
    magnify: f64,
    /// A fixed amount within rounding distance of the balance: either answer is defensible.
    touchy: bool,
    lines: usize,
}

struct Oracle<'a> {
    state: &'a State,
    model: &'a Model,
    key: &'a RunKey,
}

fn plain(text: &str) -> String {
    text.trim().to_lowercase()
}

impl<'a> Oracle<'a> {
    fn is_parent(&self, id: &str) -> bool {
        self.model
            .objects
            .values()
            .any(|o| o.parent.as_deref() == Some(id))
    }

    fn test(test: &Test, value: &str) -> bool {
        let value = plain(value);
        let one_of = |list: &[String]| list.iter().any(|x| plain(x) == value);
        match test {
            Test::Empty => value.is_empty(),
            Test::NotEmpty => !value.is_empty(),
            Test::NotIn(list) => value.is_empty() || !one_of(list),
            Test::In(list) => !value.is_empty() && one_of(list),
            Test::Contains(x) => !value.is_empty() && value.contains(&plain(x)),
            Test::StartsWith(x) => !value.is_empty() && value.starts_with(&plain(x)),
        }
    }

    fn holds(condition: &Condition, value: impl Fn(&str) -> String) -> bool {
        condition
            .0
            .iter()
            .all(|c| Self::test(&c.test, &value(&c.dimension)))
    }

    fn below(&self, object: &CostObject, ancestor: &str) -> bool {
        match &object.parent {
            None => false,
            Some(p) => p == ancestor || self.below(&self.model.objects[p], ancestor),
        }
    }

    fn picks(&self, selection: &Selection, tier: &str, o: &CostObject) -> bool {
        o.tier == tier
            && !self.is_parent(&o.id)
            && match selection {
                Selection::List(ids) => ids.contains(&o.id),
                Selection::All => !o.pass_through,
                Selection::Under(parent) => !o.pass_through && self.below(o, parent),
                Selection::Where(c) => {
                    !o.pass_through
                        && Self::holds(c, |d| o.dimensions.get(d).cloned().unwrap_or_default())
                }
            }
    }

    fn named(&self, tier: &str, value: &str) -> Option<&'a CostObject> {
        let value = plain(value);
        self.model.objects.values().find(|o| {
            o.tier == tier
                && !self.is_parent(&o.id)
                && (plain(&o.id) == value
                    || plain(&o.name) == value
                    || o.aliases.iter().any(|a| plain(a) == value))
        })
    }

    fn metric(&self, metric: &str, source: &str, target: &str) -> Option<Decimal> {
        let pair = self
            .model
            .metrics
            .iter()
            .find(|m| m.id == metric)
            .unwrap()
            .pair;
        let table = self.state.metrics.get(&MetricKey {
            metric: metric.into(),
            version: self.key.version.clone(),
            period: self.key.period,
        })?;
        let at = if pair {
            (source.to_string(), Some(target.to_string()))
        } else {
            (target.to_string(), None)
        };
        table.get(&at).copied()
    }

    fn valid(&self, v: Validity) -> bool {
        v.from.is_none_or(|p| p <= self.key.period) && v.to.is_none_or(|p| p >= self.key.period)
    }

    fn line_value(&self, line: &LineId, dimension: &str) -> String {
        let batch = self.state.batches.iter().find(|b| b.id == line.0).unwrap();
        batch
            .lines
            .dimensions
            .get(dimension)
            .map_or("", |c| c.get(line.1))
            .to_string()
    }

    /// The rules of one object in their order.
    fn rules(&self, o: &CostObject) -> Vec<&'a AllocationRule> {
        self.model
            .allocation_rules
            .iter()
            .filter(|r| {
                r.tier == o.tier && self.valid(r.valid) && self.picks(&r.sources, &r.tier, o)
            })
            .collect()
    }

    fn target_tier(&self, rule: &AllocationRule) -> &'a str {
        let at = self
            .model
            .tiers
            .iter()
            .position(|t| t.id == rule.tier)
            .unwrap();
        match rule.reach {
            Reach::Peers => &self.model.tiers[at].id,
            Reach::NextTier => &self.model.tiers[at + 1].id,
        }
    }

    fn driver_targets(
        &self,
        rule: &AllocationRule,
        targets: &Selection,
        source: &CostObject,
    ) -> Vec<&'a CostObject> {
        let tier = self.target_tier(rule);
        self.model
            .objects
            .values()
            .filter(|t| self.picks(targets, tier, t) && t.id != source.id)
            .collect()
    }

    /// Peers that can receive something from `o`: the weight must be positive, and no value
    /// negative, or the rule moves nothing.
    fn peers(&self, o: &CostObject) -> BTreeSet<Id> {
        let mut out = BTreeSet::new();
        for rule in self.rules(o) {
            if rule.reach != Reach::Peers {
                continue;
            }
            match &rule.method {
                // Refused as a whole, so it moves nothing.
                Method::Shares(list)
                    if list.iter().map(|p| p.value).sum::<Decimal>() > Decimal::HUNDRED => {}
                Method::Shares(list) | Method::Amounts(list) => out.extend(
                    list.iter()
                        .filter(|p| p.value > Decimal::ZERO)
                        .map(|p| p.object.clone()),
                ),
                Method::Driver {
                    metric,
                    targets,
                    matching,
                } => out.extend(
                    self.driver_targets(rule, targets, o)
                        .iter()
                        .filter(|_| {
                            !self.driver_targets(rule, targets, o).iter().any(|t| {
                                self.metric(metric, &o.id, &t.id)
                                    .is_some_and(|v| v < Decimal::ZERO)
                            })
                        })
                        .filter(|t| {
                            self.metric(metric, &o.id, &t.id)
                                .is_some_and(|v| v > Decimal::ZERO)
                        })
                        .filter(|t| {
                            let value = |o: &CostObject| {
                                let d = matching.as_ref().unwrap();
                                plain(o.dimensions.get(d).map_or("", String::as_str))
                            };
                            matching.is_none()
                                || !value(t).is_empty()
                                    && (value(o).is_empty() || value(o) == value(t))
                        })
                        .map(|t| t.id.clone()),
                ),
                Method::Follow { .. } | Method::Hold { .. } => unreachable!(),
            }
        }
        out
    }

    fn calculate(&self, scales: &[(Condition, Decimal)]) -> Result<Expected, Refusal> {
        let mut out = Expected {
            magnify: 1.0,
            ..Default::default()
        };
        // Order of the objects of each tier: whoever serves a peer goes before it.
        let mut order: Vec<Vec<&CostObject>> = vec![];
        for tier in &self.model.tiers {
            let mut left: Vec<&CostObject> = self
                .model
                .objects
                .values()
                .filter(|o| o.tier == tier.id && !self.is_parent(&o.id))
                .collect();
            let mut sorted = vec![];
            while !left.is_empty() {
                let served: BTreeSet<Id> = left.iter().flat_map(|o| self.peers(o)).collect();
                let Some(at) = left.iter().position(|o| !served.contains(&o.id)) else {
                    return Err(Refusal::Loop);
                };
                sorted.push(left.remove(at));
            }
            order.push(sorted);
        }

        let hundred = Frac::of(Decimal::HUNDRED);
        for batch in &self.state.batches {
            if batch.version != self.key.version || batch.period != self.key.period {
                continue;
            }
            for i in 0..batch.lines.amounts.len() {
                let line = (batch.id.clone(), i);
                let mut amount = Frac::of(batch.lines.amounts[i]);
                for (when, percent) in scales {
                    if Self::holds(when, |d| self.line_value(&line, d)) {
                        amount = amount
                            .times(&hundred.plus(&Frac::of(*percent)))
                            .over(&hundred);
                    }
                }
                let currency = batch.lines.currencies.get(i);
                if currency != self.model.settings.currency {
                    let rate = self.state.rates.get(&RateKey {
                        version: self.key.version.clone(),
                        period: self.key.period,
                        currency: currency.into(),
                    });
                    let Some(rate) = rate else {
                        return Err(Refusal::Rate);
                    };
                    amount = amount.times(&Frac::of(*rate)).over(&Frac::of(Decimal::ONE));
                }
                out.lines += 1;
                give(&mut out.ledger, &line, &amount);
                self.assign(&mut out, &line, &amount);
            }
        }

        for (at, objects) in order.iter().enumerate() {
            for o in objects {
                self.pass_on(&mut out, o, at + 1 == self.model.tiers.len());
            }
        }
        Ok(out)
    }

    fn assign(&self, out: &mut Expected, line: &LineId, amount: &Frac) {
        for rule in &self.model.assignment_rules {
            if !self.valid(rule.valid) || !Self::holds(&rule.when, |d| self.line_value(line, d)) {
                continue;
            }
            let stop = |reason| (None, reason, Some(rule.id.clone()));
            match &rule.to {
                Placement::Object(id) => {
                    give(out.before.entry(id.clone()).or_default(), line, amount);
                }
                Placement::Exclude => {
                    give(
                        out.stops.entry(stop(Reason::Excluded)).or_default(),
                        line,
                        amount,
                    );
                }
                Placement::Follow(d) => {
                    let value = self.line_value(line, d);
                    if plain(&value).is_empty() {
                        continue;
                    }
                    match self.named(&self.model.tiers[0].id, &value) {
                        Some(o) => {
                            give(out.before.entry(o.id.clone()).or_default(), line, amount);
                        }
                        None => give(
                            out.stops.entry(stop(Reason::UnknownValue)).or_default(),
                            line,
                            amount,
                        ),
                    }
                }
            }
            return;
        }
        give(
            out.stops.entry((None, Reason::NoMatch, None)).or_default(),
            line,
            amount,
        );
    }

    /// Runs the rules of one object that has received everything it will receive.
    fn pass_on(&self, out: &mut Expected, o: &CostObject, last: bool) {
        let mut left = out.before.get(&o.id).cloned().unwrap_or_default();
        for (line, amount) in out.peers.get(&o.id).cloned().unwrap_or_default() {
            give(&mut left, &line, &amount);
        }
        let hundred = Frac::of(Decimal::HUNDRED);
        for rule in self.rules(o) {
            left.retain(|_, amount| !amount.is_zero());
            if left.is_empty() {
                if let Method::Amounts(list) = &rule.method
                    && list.iter().any(|p| !p.value.is_zero())
                {
                    out.noted
                        .insert((rule.id.clone(), o.id.clone(), Reason::AboveAvailable));
                }
                continue;
            }
            // Per line: how much goes to each target, how much stops and why.
            let mut to: Vec<(LineId, Id, Frac)> = vec![];
            let mut stop: Vec<(LineId, Reason, Frac)> = vec![];
            match &rule.method {
                Method::Hold { percent } => {
                    let share = Frac::of(*percent).over(&hundred);
                    for (line, amount) in &left {
                        stop.push((line.clone(), Reason::HeldBack, amount.times(&share)));
                    }
                }
                Method::Shares(list) => {
                    let sum: Decimal = list.iter().map(|p| p.value).sum();
                    for (line, amount) in &left {
                        if sum > Decimal::HUNDRED {
                            stop.push((line.clone(), Reason::AboveAvailable, amount.clone()));
                            continue;
                        }
                        for p in list {
                            let part = amount.times(&Frac::of(p.value)).over(&hundred);
                            to.push((line.clone(), p.object.clone(), part));
                        }
                    }
                }
                Method::Amounts(list) => {
                    let sum = Frac::of(list.iter().map(|p| p.value).sum());
                    if sum.is_zero() {
                        continue;
                    }
                    let net = Frac::sum(left.values());
                    let room = net.minus(&sum);
                    // The rounding of the balance itself can tip this comparison.
                    if !room.is_zero() && room.to_f64().abs() < 1e4 {
                        out.touchy = true;
                    }
                    let whole = net.bottom == [1] && room.is_zero();
                    if room.is_zero() && !whole {
                        out.touchy = true;
                    }
                    if room.negative || net.is_zero() || net.negative {
                        let at = (rule.id.clone(), o.id.clone(), Reason::AboveAvailable);
                        out.noted.insert(at);
                        for (line, amount) in &left {
                            stop.push((line.clone(), Reason::AboveAvailable, amount.clone()));
                        }
                    } else {
                        let gross: f64 = left.values().map(|a| a.to_f64().abs()).sum();
                        out.magnify *= 1.0 + gross / net.to_f64();
                        for (line, amount) in &left {
                            for p in list {
                                let part = amount.times(&Frac::of(p.value)).over(&net);
                                to.push((line.clone(), p.object.clone(), part));
                            }
                        }
                    }
                }
                Method::Follow { dimension } => {
                    for (line, amount) in &left {
                        let value = self.line_value(line, dimension);
                        if plain(&value).is_empty() {
                            continue;
                        }
                        match self.named(self.target_tier(rule), &value) {
                            Some(t) => to.push((line.clone(), t.id.clone(), amount.clone())),
                            None => {
                                stop.push((line.clone(), Reason::UnknownValue, amount.clone()));
                            }
                        }
                    }
                }
                Method::Driver {
                    metric,
                    targets,
                    matching,
                } => {
                    let targets = self.driver_targets(rule, targets, o);
                    let pair = self.model.metrics.iter().any(|m| m.id == *metric && m.pair);
                    let weight = |t: &CostObject| self.metric(metric, &o.id, &t.id);
                    let bad = targets
                        .iter()
                        .any(|t| weight(t).is_some_and(|w| w < Decimal::ZERO));
                    for (line, amount) in &left {
                        if bad {
                            stop.push((line.clone(), Reason::NegativeDriver, amount.clone()));
                            continue;
                        }
                        let mine: Vec<&&CostObject> = match matching {
                            None => targets.iter().collect(),
                            Some(d) => {
                                let own = o.dimensions.get(d).cloned().unwrap_or_default();
                                let value = if plain(&own).is_empty() {
                                    self.line_value(line, d)
                                } else {
                                    own
                                };
                                targets
                                    .iter()
                                    .filter(|t| {
                                        let theirs = t.dimensions.get(d).map_or("", String::as_str);
                                        !plain(&value).is_empty() && plain(theirs) == plain(&value)
                                    })
                                    .collect()
                            }
                        };
                        if mine.is_empty() {
                            stop.push((line.clone(), Reason::NoTarget, amount.clone()));
                            continue;
                        }
                        let sum: Decimal = mine.iter().filter_map(|t| weight(t)).sum();
                        if sum.is_zero() {
                            stop.push((line.clone(), Reason::MissingDriver, amount.clone()));
                            continue;
                        }
                        for t in mine {
                            match weight(t) {
                                // Another source has a value for it: this pair does not exist.
                                None if pair
                                    && self
                                        .model
                                        .objects
                                        .keys()
                                        .any(|s| self.metric(metric, s, &t.id).is_some()) => {}
                                None => {
                                    let source = pair.then(|| o.id.clone());
                                    let at = (rule.id.clone(), source, t.id.clone());
                                    if amount.to_f64().abs() > 1000.0 {
                                        out.surely_missing.insert(at.clone());
                                    }
                                    out.missing.insert(at);
                                }
                                Some(w) => to.push((
                                    line.clone(),
                                    t.id.clone(),
                                    amount.times(&Frac::of(w)).over(&Frac::of(sum)),
                                )),
                            }
                        }
                    }
                }
            }
            for (line, target, part) in to {
                left.insert(line.clone(), left[&line].minus(&part));
                give(
                    out.moves.entry((o.id.clone(), target.clone())).or_default(),
                    &line,
                    &part,
                );
                let side = match rule.reach {
                    Reach::Peers => &mut out.peers,
                    Reach::NextTier => &mut out.before,
                };
                give(side.entry(target).or_default(), &line, &part);
            }
            for (line, reason, part) in stop {
                left.insert(line.clone(), left[&line].minus(&part));
                if last {
                    let at = (rule.id.clone(), o.id.clone(), reason);
                    if part.to_f64().abs() > 1000.0 {
                        out.surely_noted.insert(at.clone());
                    }
                    out.noted.insert(at);
                    continue;
                }
                let at = (Some(o.id.clone()), reason, Some(rule.id.clone()));
                give(out.stops.entry(at).or_default(), &line, &part);
            }
        }
        if !last {
            for (line, amount) in &left {
                let at = (Some(o.id.clone()), Reason::NoRule, None);
                give(out.stops.entry(at).or_default(), line, amount);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Random models
// ---------------------------------------------------------------------------------------------

/// SplitMix64.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len())]
    }

    fn some<T: Clone>(&mut self, list: &[T], percent: usize) -> Vec<T> {
        list.iter()
            .filter(|_| self.chance(percent))
            .cloned()
            .collect()
    }

    fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in (1..list.len()).rev() {
            list.swap(i, self.below(i + 1));
        }
    }

    fn amount(&mut self) -> Decimal {
        let raw = match self.below(12) {
            0 => 1,
            1 => self.below(1000) as i128,
            2 => 100_000_000_000_000 * Decimal::ONE.raw(),
            3 => (self.next() % 100_000_000_000_000) as i128 * Decimal::ONE.raw() + 7,
            4 => 0,
            5 | 6 => (self.next() % 5_000_000_000_000_000) as i128,
            _ => (self.below(2_000_000) as i128) * Decimal::ONE.raw() / 100,
        };
        Decimal::from_raw(if self.chance(25) { -raw } else { raw })
    }

    fn weight(&mut self) -> Option<Decimal> {
        Some(match self.below(40) {
            0..=6 => return None,
            7..=9 => Decimal::ZERO,
            10 => Decimal::from_raw(-1 - (self.next() % 3_000_000_000_000) as i128),
            11 => Decimal::from_raw(1),
            12 => Decimal::MAX_INPUT,
            13..=16 => Decimal::from_raw((self.next() % 900_000_000_000_000) as i128),
            _ => Decimal::from_units(1 + self.below(300) as i64),
        })
    }
}

const SITES: [&str; 5] = ["north", "South", " NORTH ", "south", "Île"];

struct Case {
    state: State,
    key: RunKey,
    /// What the scenario, if any, comes to.
    laid: State,
    scales: Vec<(Condition, Decimal)>,
}

fn condition(dice: &mut Dice) -> Condition {
    let clause = |dice: &mut Dice| {
        let dimension = (*dice.pick(&["site", "tag", "team"])).to_string();
        let word = |dice: &mut Dice| match dice.below(4) {
            0 => format!("t{}-o{}", dice.below(4), dice.below(4)),
            _ => (*dice.pick(&["NORTH", "south ", "ops", "Dev", "o", "île"])).to_string(),
        };
        let test = match dice.below(6) {
            0 => Test::In(vec![word(dice), word(dice)]),
            1 => Test::NotIn(vec![word(dice)]),
            2 => Test::Contains(word(dice)),
            3 => Test::StartsWith(word(dice)),
            4 => Test::Empty,
            _ => Test::NotEmpty,
        };
        Clause { dimension, test }
    };
    let n = *dice.pick(&[0, 1, 1, 1, 2]);
    Condition((0..n).map(|_| clause(dice)).collect())
}

fn validity(dice: &mut Dice) -> Validity {
    let p = |s: &str| Some(s.parse().unwrap());
    let (from, to) = match dice.below(12) {
        0 => (p("2026-04"), None),
        1 => (None, p("2026-02")),
        2 => (p("2026-03"), p("2026-03")),
        3 => (p("2025-01"), p("2027-01")),
        _ => (None, None),
    };
    Validity { from, to }
}

struct Names {
    leaves: Vec<Vec<Id>>,
    groups: Vec<Vec<Id>>,
}

fn selection(dice: &mut Dice, names: &Names, tier: usize) -> Selection {
    match dice.below(6) {
        0 | 1 => Selection::All,
        2 => Selection::Where(condition(dice)),
        3 if !names.groups[tier].is_empty() => {
            Selection::Under(dice.pick(&names.groups[tier]).clone())
        }
        _ => {
            let list = dice.some(&names.leaves[tier], 60);
            if list.is_empty() {
                Selection::All
            } else {
                Selection::List(list)
            }
        }
    }
}

fn allocation(
    dice: &mut Dice,
    names: &Names,
    tier: usize,
    id: String,
    amounts: &[Decimal],
) -> AllocationRule {
    let last = tier + 1 == names.leaves.len();
    let reach = if last || dice.chance(30) {
        Reach::Peers
    } else {
        Reach::NextTier
    };
    let target = if reach == Reach::Peers {
        tier
    } else {
        tier + 1
    };
    let mut sources = selection(dice, names, tier);
    let mut pool = names.leaves[target].clone();
    let mut aimed = None;
    // Most peer rules go from a lower object to higher ones, so that chains outnumber loops.
    if reach == Reach::Peers && pool.len() > 1 && dice.chance(85) {
        let cut = 1 + dice.below(pool.len() - 1);
        sources = Selection::List(pool[..cut].to_vec());
        if cut > 1 && dice.chance(60) {
            sources = Selection::List(vec![pool[cut - 1].clone()]);
        }
        pool = pool[cut..].to_vec();
        aimed = Some(Selection::List(pool.clone()));
    }
    let method = match dice.below(if reach == Reach::Peers { 8 } else { 12 }) {
        0..=3 => Method::Driver {
            metric: (*dice.pick(&["users", "users", "hours"])).into(),
            targets: aimed.unwrap_or_else(|| selection(dice, names, target)),
            matching: dice
                .chance(35)
                .then(|| (*dice.pick(&["site", "site", "team"])).into()),
        },
        4 | 5 => {
            let mut list = dice.some(&pool, 60);
            if list.is_empty() {
                list.push(pool[0].clone());
            }
            let n = list.len();
            let kind = dice.below(4);
            Method::Shares(
                list.into_iter()
                    .enumerate()
                    .map(|(i, object)| Portion {
                        object,
                        value: match kind {
                            // Exactly 100, however many there are.
                            0 if i + 1 == n => {
                                Decimal::from_units(100 - 30 * (n as i64 - 1)).max(Decimal::ZERO)
                            }
                            0 => Decimal::from_units(30),
                            1 => Decimal::from_raw((dice.next() % 45_000_000_000_000) as i128),
                            _ => *dice.pick(&[
                                Decimal::ZERO,
                                Decimal::from_units(10),
                                Decimal::from_units(25),
                                Decimal::from_raw(33_333_333_333_333),
                                Decimal::from_units(60),
                            ]),
                        },
                    })
                    .collect(),
            )
        }
        6 | 7 => {
            let mut list = dice.some(&pool, 50);
            if list.is_empty() {
                list.push(pool[0].clone());
            }
            let total: Decimal = amounts.iter().copied().sum();
            Method::Amounts(
                list.into_iter()
                    .map(|object| Portion {
                        object,
                        value: match dice.below(7) {
                            0 => Decimal::ZERO,
                            1 => total.abs().min(Decimal::MAX_INPUT),
                            2 if !amounts.is_empty() => dice.pick(amounts).abs(),
                            3 => Decimal::from_raw(1 + dice.below(5) as i128),
                            4 => Decimal::from_raw((dice.next() % 90_000_000_000_000) as i128),
                            _ => Decimal::from_units(dice.below(2000) as i64),
                        },
                    })
                    .collect(),
            )
        }
        8..=10 => Method::Follow {
            dimension: (*dice.pick(&["tag", "tag", "team"])).into(),
        },
        _ => Method::Hold {
            percent: *dice.pick(&[
                Decimal::ZERO,
                Decimal::from_units(20),
                Decimal::from_raw(12_345_678_901_234),
                Decimal::HUNDRED,
            ]),
        },
    };
    AllocationRule {
        name: format!("Rule {id}"),
        id,
        tier: format!("t{tier}"),
        sources,
        reach,
        method,
        valid: validity(dice),
    }
}

fn table(dice: &mut Dice, names: &Names, pair: bool) -> Vec<MetricValue> {
    let mut out = vec![];
    for (tier, leaves) in names.leaves.iter().enumerate() {
        for object in leaves {
            let mut ends = vec![None];
            if pair {
                ends = leaves
                    .iter()
                    .chain(names.leaves.get(tier + 1).into_iter().flatten())
                    .filter(|t| *t != object)
                    .map(|t| Some(t.clone()))
                    .collect();
            }
            for to in ends {
                if let Some(value) = dice.weight() {
                    out.push(MetricValue {
                        object: object.clone(),
                        to,
                        value: Some(value),
                    });
                }
            }
        }
    }
    out
}

fn case(seed: u64) -> Case {
    let dice = &mut Dice(seed);
    let mut m = common::model(&["t0", "t1", "t2", "t3"][..1 + dice.below(4)]);
    m.dimensions.push(Dimension {
        id: "team".into(),
        name: "team".into(),
    });
    m.metrics = [("users", false), ("hours", true)]
        .map(|(id, pair)| Metric {
            id: id.into(),
            name: id.into(),
            unit: String::new(),
            pair,
        })
        .to_vec();
    let mut names = Names {
        leaves: vec![],
        groups: vec![],
    };
    for t in 0..m.tiers.len() {
        let tier = format!("t{t}");
        let mut groups = vec![];
        for g in 0..*dice.pick(&[0, 0, 1, 2]) {
            let id = format!("{tier}-g{g}");
            let mut o = object(&id, &tier);
            o.parent = (g > 0 && dice.chance(70)).then(|| format!("{tier}-g{}", g - 1));
            m.objects.insert(id.clone(), o);
            groups.push(id);
        }
        let mut leaves = vec![];
        for i in 0..1 + dice.below(5) {
            let id = format!("{tier}-o{i}");
            let mut o = object(&id, &tier);
            o.name = format!("Name {id}");
            o.aliases = vec![format!("{id} Old")];
            o.pass_through = dice.chance(15);
            if !groups.is_empty() && dice.chance(60) {
                o.parent = Some(dice.pick(&groups).clone());
            }
            if dice.chance(60) {
                o.dimensions
                    .insert("site".into(), (*dice.pick(&SITES)).into());
            } else if dice.chance(20) {
                o.dimensions.insert("site".into(), "  ".into());
            }
            if dice.chance(30) {
                o.dimensions
                    .insert("team".into(), (*dice.pick(&["ops", "DEV"])).into());
            }
            m.objects.insert(id.clone(), o);
            leaves.push(id);
        }
        // A group without members would be an ordinary object.
        for g in &groups {
            if !m
                .objects
                .values()
                .any(|o| o.parent.as_deref() == Some(g.as_str()))
            {
                leaves.push(g.clone());
            }
        }
        groups.retain(|g| !leaves.contains(g));
        names.leaves.push(leaves);
        names.groups.push(groups);
    }

    let placements = 1 + dice.below(4);
    for i in 0..placements {
        let to = match dice.below(8) {
            0 => Placement::Exclude,
            1 | 2 => Placement::Follow((*dice.pick(&["tag", "team"])).into()),
            _ => Placement::Object(dice.pick(&names.leaves[0]).clone()),
        };
        m.assignment_rules.push(AssignmentRule {
            id: format!("a{i}"),
            name: format!("Place {i}"),
            when: if i == placements - 1 && dice.chance(80) || dice.chance(20) {
                Condition::default()
            } else {
                condition(dice)
            },
            to,
            valid: validity(dice),
        });
    }

    let mut commands = vec![];
    let mut all = vec![];
    let version = |id: &str| Version {
        id: id.into(),
        name: id.into(),
    };
    commands.push(Command::PutVersion {
        version: version("budget"),
    });
    for b in 0..1 + dice.below(4) {
        // One import is a decoy in another version or period.
        let decoy = b == 3;
        let mut columns: Vec<(Id, ColumnBuilder)> = dice
            .some(&["tag", "site", "team"], 75)
            .into_iter()
            .map(|d| (d.to_string(), ColumnBuilder::default()))
            .collect();
        let mut currencies = ColumnBuilder::default();
        let mut amounts = vec![];
        let small = dice.chance(60);
        for _ in 0..dice.below(12) {
            let mut amount = dice.amount();
            if small && amount.abs() > Decimal::from_units(100_000) {
                amount = Decimal::from_units(dice.below(5000) as i64);
            }
            amounts.push(amount);
            currencies.push(match dice.below(40) {
                0..=5 => "USD",
                6 | 7 => "JPY",
                8 if dice.chance(20) => "GBP",
                _ => "EUR",
            });
            for (d, column) in &mut columns {
                let value = match (d.as_str(), dice.below(10)) {
                    (_, 0 | 1) => String::new(),
                    ("site", 2) => "nowhere".into(),
                    ("site", _) => (*dice.pick(&SITES)).into(),
                    ("team", _) => (*dice.pick(&["ops", "Ops", "dev"])).into(),
                    (_, 2) => "CRM-old".into(),
                    (_, 3) if !names.groups.concat().is_empty() => {
                        dice.pick(&names.groups.concat()).clone()
                    }
                    _ => {
                        // Mostly the last tiers, where following a value makes sense.
                        let from = names.leaves.len() / 2;
                        let tiers = &names.leaves[if dice.chance(70) { from } else { 0 }..];
                        let id = dice.pick(&tiers.concat()).clone();
                        match dice.below(6) {
                            0 => id.to_uppercase(),
                            1 => format!("  {id} "),
                            2 => format!("{id} OLD"),
                            3 => format!("name {id}"),
                            _ => id,
                        }
                    }
                };
                column.push(&value);
            }
        }
        if !decoy {
            all.extend(amounts.iter().copied());
        }
        commands.push(Command::AddBatch {
            batch: Arc::new(Batch {
                id: format!("b{b}"),
                source: "test".into(),
                version: if decoy && dice.chance(50) {
                    "budget"
                } else {
                    "actuals"
                }
                .into(),
                period: if decoy { period().next() } else { period() },
                file_name: format!("b{b}.csv"),
                sha256: String::new(),
                imported_at: String::new(),
                author: String::new(),
                rejected: vec![],
                lines: Lines {
                    rows: (0..amounts.len() as u32).collect(),
                    amounts,
                    currencies: currencies.finish(),
                    dimensions: columns.into_iter().map(|(d, c)| (d, c.finish())).collect(),
                },
            }),
        });
    }
    for t in 0..names.leaves.len() {
        let last = t + 1 == names.leaves.len();
        for i in 0..dice.below(if last { 3 } else { 6 }) {
            if last && names.leaves[t].len() < 2 {
                continue;
            }
            let rule = allocation(dice, &names, t, format!("r{t}{i}"), &all);
            m.allocation_rules.push(rule);
        }
    }
    dice.shuffle(&mut m.allocation_rules);

    for (metric, pair) in [("users", false), ("hours", true)] {
        commands.push(Command::SetMetricValues {
            metric: metric.into(),
            version: "actuals".into(),
            period: period(),
            values: table(dice, &names, pair),
            replace: true,
        });
    }
    for (currency, rate) in [("USD", "0.923456789012"), ("JPY", "0.0061")] {
        commands.push(Command::SetRate {
            version: "actuals".into(),
            period: period(),
            currency: currency.into(),
            rate: Some(rate.parse().unwrap()),
        });
    }

    let mut scales = vec![];
    let mut laid = vec![];
    let scenario = dice.chance(25);
    if scenario {
        let mut changes = vec![];
        for _ in 0..1 + dice.below(3) {
            if dice.chance(60) {
                let scale = (
                    condition(dice),
                    *dice.pick(&[
                        Decimal::from_units(10),
                        -Decimal::from_units(25),
                        -Decimal::HUNDRED,
                        Decimal::from_raw(3_333_333_333_333),
                    ]),
                );
                scales.push(scale.clone());
                changes.push(Change::ScaleLedger {
                    when: scale.0,
                    percent: scale.1,
                });
                continue;
            }
            let command = match dice.below(3) {
                0 if names.leaves.len() > 1 => {
                    let rule = allocation(dice, &names, 0, format!("s{}", laid.len()), &all);
                    Command::PutAllocationRule {
                        rule,
                        position: Some(0),
                    }
                }
                1 => Command::SetRate {
                    version: "actuals".into(),
                    period: period(),
                    currency: "USD".into(),
                    rate: Some("1.1".parse().unwrap()),
                },
                _ => Command::SetMetricValues {
                    metric: "users".into(),
                    version: "actuals".into(),
                    period: period(),
                    values: table(dice, &names, false),
                    replace: dice.chance(50),
                },
            };
            laid.push(command.clone());
            changes.push(Change::Command(command));
        }
        commands.push(Command::PutScenario {
            scenario: Scenario {
                id: "what-if".into(),
                name: "What if".into(),
                version: "actuals".into(),
                changes,
            },
        });
    }

    let problems = m.problems();
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let mut doc = Document::new(m);
    doc.apply(commands, "test", "", None)
        .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    let state = doc.state().clone();
    if !laid.is_empty() {
        doc.apply(laid, "test", "", None)
            .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
    Case {
        state,
        laid: doc.state().clone(),
        key: RunKey {
            version: "actuals".into(),
            period: period(),
            scenario: scenario.then(|| "what-if".into()),
        },
        scales,
    }
}

// ---------------------------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------------------------

type Counts = BTreeMap<String, usize>;

fn count(counts: &mut Counts, what: impl Into<String>) {
    *counts.entry(what.into()).or_default() += 1;
}

fn near(found: Decimal, expected: &Frac, tolerance: f64) -> bool {
    Frac::of(found).minus(expected).to_f64().abs() <= tolerance
}

struct Checker<'a> {
    run: &'a Run,
    expected: &'a Expected,
    tolerance: f64,
    wrong: Vec<String>,
}

impl Checker<'_> {
    fn figure(&mut self, what: &str, found: Decimal, expected: Option<&Parts>) {
        let expected = expected.map_or_else(Frac::zero, |p| Frac::sum(p.values()));
        if !near(found, &expected, self.tolerance) {
            self.wrong.push(format!(
                "{what}: engine {found}, oracle {:.12}",
                expected.to_f64() / 1e12
            ));
        }
    }

    /// Lines add up exactly, and each one's share is what the oracle moved.
    fn traced(&mut self, target: &TraceTarget, amount: Decimal, expected: &Parts) {
        let t = match trace(self.run, target) {
            Ok(t) => t,
            Err(e) => {
                self.wrong.push(format!("trace {target:?}: {e}"));
                return;
            }
        };
        let sum: Decimal = t.lines.iter().map(|l| l.share).sum();
        if t.amount != amount || sum != amount {
            self.wrong.push(format!(
                "trace {target:?}: figure {amount}, trace {}, lines {sum}",
                t.amount
            ));
        }
        let mut found: BTreeMap<LineId, Decimal> = BTreeMap::new();
        for l in &t.lines {
            let id = self.run.batches[l.batch as usize].batch.id.clone();
            if found.insert((id, l.line as usize), l.share).is_some() {
                self.wrong
                    .push(format!("trace {target:?}: line {} twice", l.line));
            }
        }
        let zero = Frac::zero();
        let lines: BTreeSet<&LineId> = found.keys().chain(expected.keys()).collect();
        for line in lines {
            let share = found.get(line).copied().unwrap_or_default();
            let theirs = expected.get(line).unwrap_or(&zero);
            // Going back adds one division for every one made going forward.
            if !near(share, theirs, 2.0 * self.tolerance) {
                self.wrong.push(format!(
                    "trace {target:?} line {line:?}: engine {share}, oracle {:.12}",
                    theirs.to_f64() / 1e12
                ));
            }
        }
    }
}

fn compare_all(run: &Run, expected: &Expected) -> Vec<String> {
    let roundings = 2 * (expected.lines + run.flows.len() + run.unallocated.len());
    let mut c = Checker {
        run,
        expected,
        tolerance: roundings as f64 * expected.magnify,
        wrong: run.check(),
    };
    let expected = c.expected;
    c.figure("ledger total", run.ledger_total, Some(&expected.ledger));

    let costs = object_costs(&[run]);
    let mut sums: BTreeMap<(Id, bool), Parts> = BTreeMap::new();
    for ((from, to), parts) in &expected.moves {
        let peers = run.model.objects[from].tier == run.model.objects[to].tier;
        let slot = sums.entry((from.clone(), peers)).or_default();
        for (line, amount) in parts {
            give(slot, line, amount);
        }
    }
    let mut stops: BTreeMap<Id, Parts> = BTreeMap::new();
    for ((object, ..), parts) in &expected.stops {
        if let Some(object) = object {
            for (line, amount) in parts {
                give(stops.entry(object.clone()).or_default(), line, amount);
            }
        }
    }
    for (id, cost) in &costs {
        c.figure(
            &format!("{id} arrived"),
            cost.arrived,
            expected.before.get(id),
        );
        c.figure(
            &format!("{id} from peers"),
            cost.from_peers,
            expected.peers.get(id),
        );
        let key = |peers| (id.clone(), peers);
        c.figure(
            &format!("{id} to peers"),
            cost.to_peers,
            sums.get(&key(true)),
        );
        c.figure(
            &format!("{id} passed on"),
            cost.passed_on,
            sums.get(&key(false)),
        );
        c.figure(
            &format!("{id} unallocated"),
            cost.unallocated,
            stops.get(id),
        );
        let mut all = expected.before.get(id).cloned().unwrap_or_default();
        for (line, amount) in expected.peers.get(id).into_iter().flatten() {
            give(&mut all, line, amount);
        }
        for (line, amount) in sums.get(&key(true)).into_iter().flatten() {
            give(&mut all, line, &Frac::zero().minus(amount));
        }
        c.traced(&TraceTarget::Object(id.clone()), cost.net(), &all);
        let before = expected.before.get(id).cloned().unwrap_or_default();
        c.traced(&TraceTarget::Arrived(id.clone()), cost.arrived, &before);
    }

    // Unallocated cost by place, reason and rule, both ways.
    let mut found: BTreeMap<(Option<Id>, Reason, Option<Id>), Decimal> = BTreeMap::new();
    for row in unallocated_table(&[run]) {
        *found.entry((row.object, row.reason, row.rule)).or_default() += row.amount;
    }
    let keys: BTreeSet<_> = found.keys().chain(expected.stops.keys()).cloned().collect();
    for at in keys {
        let parts = expected.stops.get(&at).cloned().unwrap_or_default();
        let amount = found.get(&at).copied().unwrap_or_default();
        c.figure(&format!("stopped {at:?}"), amount, Some(&parts));
        if found.contains_key(&at) && (at.0.is_some() || !parts.is_empty()) {
            let target = TraceTarget::Unallocated {
                object: at.0,
                reason: at.1,
                rule: at.2,
                detail: None,
            };
            c.traced(&target, amount, &parts);
        }
    }

    let mut found: BTreeMap<(Id, Id), Decimal> = BTreeMap::new();
    for row in moves(&[run]) {
        if let Some(from) = row.from {
            found.insert((from, row.to), row.amount);
        }
    }
    let keys: BTreeSet<_> = found.keys().chain(expected.moves.keys()).cloned().collect();
    for at in keys {
        let parts = expected.moves.get(&at).cloned().unwrap_or_default();
        let amount = found.get(&at).copied().unwrap_or_default();
        c.figure(&format!("moved {at:?}"), amount, Some(&parts));
        if found.contains_key(&at) {
            let (from, to) = at;
            c.traced(&TraceTarget::Move { from, to }, amount, &parts);
        }
    }

    // Exact: every tier accounts for the whole ledger, charges and credits apart included.
    for row in reconciliation(&[run]) {
        if row.arrived + row.unallocated_before != run.ledger_total
            || row.charges + row.credits != row.arrived
        {
            c.wrong.push(format!("tier does not reconcile: {row:?}"));
        }
    }

    let mut warned = BTreeSet::new();
    let mut noted = BTreeSet::new();
    for w in &run.warnings {
        if w.missing.is_empty() {
            noted.insert((
                run.model.allocation_rules[w.rule as usize].id.clone(),
                run.objects[w.object.unwrap() as usize].id.clone(),
                w.reason,
            ));
        }
        for o in &w.missing {
            warned.insert((
                run.model.allocation_rules[w.rule as usize].id.clone(),
                w.object.map(|o| run.objects[o as usize].id.clone()),
                run.objects[*o as usize].id.clone(),
            ));
        }
    }
    if !warned.is_subset(&expected.missing) || !expected.surely_missing.is_subset(&warned) {
        c.wrong.push(format!(
            "warnings: engine {warned:?}, oracle {:?}",
            expected.missing
        ));
    }
    if !noted.is_subset(&expected.noted) || !expected.surely_noted.is_subset(&noted) {
        c.wrong.push(format!(
            "notes: engine {noted:?}, oracle {:?}",
            expected.noted
        ));
    }
    c.wrong
}

/// Every figure a user can see, for exact comparison between two runs. Unknown values are shown
/// in the first spelling met, so rows are folded and sorted.
fn seen(run: &Run) -> Vec<String> {
    let mut out: Vec<String> = unallocated_table(&[run])
        .iter()
        .map(|row| format!("{row:?}").to_lowercase())
        .collect();
    out.extend(run.warnings.iter().map(|w| {
        let rule = &run.model.allocation_rules[w.rule as usize].id;
        format!("{rule} {:?} {}", w.missing, w.detail.to_lowercase())
    }));
    out.sort();
    out.extend(reconciliation(&[run]).iter().map(|r| format!("{r:?}")));
    out.extend(object_costs(&[run]).iter().map(|r| format!("{r:?}")));
    out.extend(moves(&[run]).iter().map(|r| format!("{r:?}")));
    out
}

/// The share of every line in every object, whatever the order of imports.
fn shares(run: &Run) -> Vec<(Id, Id, u32, Decimal)> {
    let mut out = vec![];
    for o in &run.objects {
        let t = trace(run, &TraceTarget::Object(o.id.clone())).unwrap();
        out.extend(t.lines.iter().map(|l| {
            let batch = run.batches[l.batch as usize].batch.id.clone();
            (o.id.clone(), batch, l.line, l.share)
        }));
    }
    out.sort();
    out
}

fn cover(counts: &mut Counts, model: &Model, run: &Run) {
    let used: BTreeSet<u32> = run.flows.iter().map(|f| f.rule).collect();
    for (i, r) in model.allocation_rules.iter().enumerate() {
        let method = match &r.method {
            Method::Driver {
                metric, matching, ..
            } => format!(
                "driver {metric}{}",
                if matching.is_some() { " matching" } else { "" }
            ),
            Method::Shares(_) => "shares".into(),
            Method::Amounts(_) => "amounts".into(),
            Method::Follow { .. } => "follow".into(),
            Method::Hold { .. } => "hold".into(),
        };
        let moved = if used.contains(&(i as u32)) {
            " that moved cost"
        } else {
            ""
        };
        count(counts, format!("rule: {method} {:?}{moved}", r.reach));
        let kind = |s: &Selection| match s {
            Selection::All => "all",
            Selection::List(_) => "list",
            Selection::Where(_) => "where",
            Selection::Under(_) => "under",
        };
        count(counts, format!("sources: {}", kind(&r.sources)));
        if let Method::Driver { targets, .. } = &r.method {
            count(counts, format!("targets: {}", kind(targets)));
        }
    }
    for u in &run.unallocated {
        count(counts, format!("stopped: {:?}", u.reason));
    }
    count(counts, format!("tiers: {}", model.tiers.len()));
    if !run.warnings.is_empty() {
        count(counts, "with warnings");
    }
    if run.key.scenario.is_some() {
        count(counts, "scenarios");
    }
}

/// Compares `n` random cases and returns what was covered.
fn sweep(first: u64, n: u64) -> Counts {
    let mut counts = Counts::new();
    let mut failures = vec![];
    for seed in first..first + n {
        let case = case(seed);
        let oracle = Oracle {
            state: &case.laid,
            model: &case.laid.model,
            key: &case.key,
        };
        let expected = oracle.calculate(&case.scales);
        let found = run(&case.state, &case.key);
        let (expected, r) = match (expected, found) {
            (Ok(e), Ok(r)) => (e, r),
            (Err(Refusal::Loop), Err(Error::Loop(path))) => {
                count(&mut counts, "refused: loop");
                if path.len() < 2 || path.first() != path.last() {
                    failures.push(format!("seed {seed}: odd loop path {path:?}"));
                }
                continue;
            }
            (Err(Refusal::Rate), Err(Error::MissingRate(_))) => {
                count(&mut counts, "refused: rate");
                continue;
            }
            // Both hold; which one is told first does not matter.
            (Err(_), Err(Error::Loop(_) | Error::MissingRate(_))) => {
                count(&mut counts, "refused: both");
                continue;
            }
            (e, f) => {
                failures.push(format!(
                    "seed {seed}: oracle {:?}, engine {:?}",
                    e.err(),
                    f.err()
                ));
                continue;
            }
        };
        cover(&mut counts, &case.laid.model, &r);
        if expected.touchy {
            count(&mut counts, "skipped: fixed amount at the balance");
            let wrong = r.check();
            assert!(wrong.is_empty(), "seed {seed}: {wrong:?}");
            continue;
        }
        count(&mut counts, "compared");
        if expected.magnify > 1e3 {
            count(
                &mut counts,
                "compared with a tolerance above 1000 units a move",
            );
        }
        for problem in compare_all(&r, &expected).into_iter().take(4) {
            failures.push(format!("seed {seed}: {problem}"));
        }
    }
    println!("{counts:#?}");
    assert!(
        failures.is_empty(),
        "{} failures\n{}",
        failures.len(),
        failures[..failures.len().min(25)].join("\n")
    );
    counts
}

#[test]
fn fractions_are_exact() {
    let f = |a: i64, b: i64| {
        Frac::of(Decimal::from_raw(a.into())).over(&Frac::of(Decimal::from_raw(b.into())))
    };
    let third = f(1, 3);
    let one = third.plus(&third).plus(&third);
    assert!(one.minus(&f(1, 1)).is_zero());
    assert!(f(-7, 6).plus(&f(7, 12)).minus(&f(-7, 12)).is_zero());
    let mut x = f(1, 1);
    for i in 1..200 {
        x = x.times(&f(1_000_000_007 + i, 998_244_353 - i));
    }
    for i in 1..200 {
        x = x.over(&f(1_000_000_007 + i, 998_244_353 - i));
    }
    assert!(x.minus(&f(1, 1)).is_zero());
    assert_eq!(f(-5, 4).to_f64(), -1.25);
}

/// Cases of each of the four sweeps.
const SWEEP: u64 = 25_000;

#[test]
fn matches_the_oracle_1() {
    sweep(0, SWEEP);
}

#[test]
fn matches_the_oracle_2() {
    sweep(1_000_000, SWEEP);
}

#[test]
fn matches_the_oracle_3() {
    sweep(2_000_000, SWEEP);
}

#[test]
fn matches_the_oracle_4() {
    sweep(3_000_000, SWEEP);
}

/// The same case with every import mirrored by a credit note for the same lines.
fn mirrored(state: &State) -> State {
    let mut state = state.clone();
    for batch in state.batches.clone() {
        let mut credit = (*batch).clone();
        credit.id += "-credit";
        for amount in &mut credit.lines.amounts {
            *amount = -*amount;
        }
        state.batches.push(Arc::new(credit));
    }
    state
}

fn runnable(first: u64, n: u64) -> impl Iterator<Item = (u64, Case, Run)> {
    (first..first + n).filter_map(|seed| {
        let case = case(seed);
        let r = run(&case.state, &case.key).ok()?;
        Some((seed, case, r))
    })
}

#[test]
fn an_invoice_and_its_credit_note_cancel_exactly() {
    for (seed, case, _) in runnable(10_000_000, 2000) {
        let r = run(&mirrored(&case.state), &case.key).unwrap();
        assert!(r.check().is_empty(), "seed {seed}");
        assert!(r.ledger_total.is_zero(), "seed {seed}");
        for (id, c) in object_costs(&[&r]) {
            assert_eq!(c, ObjectCost::default(), "seed {seed}: {id}");
        }
        for row in unallocated_table(&[&r]) {
            assert!(row.amount.is_zero(), "seed {seed}: {row:?}");
        }
    }
}

#[test]
fn credits_alone_are_the_opposite_of_charges() {
    for (seed, case, r) in runnable(11_000_000, 2000) {
        // A fixed positive amount treats a negative balance differently on purpose.
        let fixed = |r: &AllocationRule| matches!(r.method, Method::Amounts(_));
        if r.model.allocation_rules.iter().any(fixed) {
            continue;
        }
        let mut state = mirrored(&case.state);
        state.batches.drain(..case.state.batches.len());
        let m = run(&state, &case.key).unwrap();
        let (a, b) = (object_costs(&[&r]), object_costs(&[&m]));
        for (id, a) in a {
            assert_eq!(a.net(), -b[&id].net(), "seed {seed}: {id}");
            assert_eq!(a.unallocated, -b[&id].unallocated, "seed {seed}: {id}");
        }
    }
}

#[test]
fn a_second_run_is_identical() {
    for (seed, case, r) in runnable(12_000_000, 1000) {
        let again = run(&case.state, &case.key).unwrap();
        assert_eq!(seen(&r), seen(&again), "seed {seed}");
        assert_eq!(shares(&r), shares(&again), "seed {seed}");
    }
}

/// Rebuilds the state from nothing, with imports, objects and values in another order.
fn shuffled(state: &State, dice: &mut Dice) -> State {
    let mut empty = (*state.model).clone();
    let objects = std::mem::take(&mut empty.objects);
    let assignment = std::mem::take(&mut empty.assignment_rules);
    let allocation = std::mem::take(&mut empty.allocation_rules);
    let mut commands: Vec<Command> = objects
        .into_values()
        .map(|object| Command::PutObject { object })
        .collect();
    commands.extend(
        state
            .versions
            .iter()
            .map(|v| Command::PutVersion { version: v.clone() }),
    );
    commands.extend(
        state
            .batches
            .iter()
            .map(|b| Command::AddBatch { batch: b.clone() }),
    );
    for (key, table) in &state.metrics {
        for ((object, to), value) in &**table {
            commands.push(Command::SetMetricValues {
                metric: key.metric.clone(),
                version: key.version.clone(),
                period: key.period,
                values: vec![MetricValue {
                    object: object.clone(),
                    to: to.clone(),
                    value: Some(*value),
                }],
                replace: false,
            });
        }
    }
    for (key, rate) in &state.rates {
        commands.push(Command::SetRate {
            version: key.version.clone(),
            period: key.period,
            currency: key.currency.clone(),
            rate: Some(*rate),
        });
    }
    commands.extend(state.scenarios.iter().map(|s| Command::PutScenario {
        scenario: s.clone(),
    }));
    dice.shuffle(&mut commands);
    // The order of rules means something and is kept.
    commands.extend(
        assignment
            .into_iter()
            .map(|rule| Command::PutAssignmentRule {
                rule,
                position: None,
            }),
    );
    commands.extend(
        allocation
            .into_iter()
            .map(|rule| Command::PutAllocationRule {
                rule,
                position: None,
            }),
    );
    let mut doc = Document::new(empty);
    doc.apply(commands, "test", "", None).unwrap();
    doc.state().clone()
}

/// Cases whose figures, or line shares, move when everything is entered in another order.
fn moved_by_order<T: PartialEq>(first: u64, n: u64, view: impl Fn(&Run) -> T) -> Vec<u64> {
    runnable(first, n)
        .filter(|(seed, case, r)| {
            let other = shuffled(&case.state, &mut Dice(*seed));
            view(r) != view(&run(&other, &case.key).unwrap())
        })
        .map(|(seed, ..)| seed)
        .collect()
}

#[test]
fn the_order_of_imports_and_commands_changes_no_figure() {
    assert_eq!(moved_by_order(13_000_000, 4000, seen), Vec::<u64>::new());
}

#[test]
fn the_order_of_imports_changes_no_line_share() {
    assert_eq!(moved_by_order(14_000_000, 4000, shares), Vec::<u64>::new());
}

/// The breakdown of one run, as members of the row and the column with their figure.
fn grid(run: &Run, tier: &Tier, row: Axis, column: Option<Axis>) -> BTreeMap<(Key, Key), Decimal> {
    let mut question = Analysis::new(&tier.id, vec![row]);
    question.columns = column;
    let runs = [run];
    let series = Series {
        name: "",
        runs: &runs,
    };
    let p = pivot(&[series], &question).unwrap();
    assert_eq!(p.total(), run.ledger_total, "{question:?}");
    let mut out = BTreeMap::new();
    for row in &p.rows {
        for (column, cell) in p.columns.iter().zip(&row.cells) {
            out.insert((row.member.key.clone(), column.key.clone()), *cell);
        }
    }
    out
}

fn margin(grid: &BTreeMap<(Key, Key), Decimal>, row: bool) -> BTreeMap<Key, Decimal> {
    let mut out: BTreeMap<Key, Decimal> = BTreeMap::new();
    for ((r, c), amount) in grid {
        *out.entry(if row { r } else { c }.clone()).or_default() += *amount;
    }
    out.retain(|_, amount| !amount.is_zero());
    out
}

/// By object, what the tier table says; by value, what the ledger says; both to the last decimal.
/// Where they cross, what the traces say.
#[test]
fn a_breakdown_agrees_with_the_tables_the_ledger_and_the_traces() {
    let mut crossed = 0;
    for (seed, case, r) in runnable(15_000_000, 1500) {
        let mut by_value: BTreeMap<(Id, Key), Decimal> = BTreeMap::new();
        for b in &r.batches {
            for line in 0..b.cells.len() {
                for d in &r.model.dimensions {
                    let value = fold(b.batch.lines.dimension(&d.id, line));
                    let key = match value.as_str() {
                        "" => Key::None,
                        v => Key::Value(v.into()),
                    };
                    *by_value.entry((d.id.clone(), key)).or_default() += b.amount(line);
                }
            }
        }
        let rows = reconciliation(&[&r]);
        let of_tier = |t: usize| {
            let mut out: BTreeMap<Key, Decimal> = tier_costs(&[&r], &r.model.tiers[t].id)
                .into_iter()
                .map(|(id, c)| (Key::Value(id), c.net()))
                .collect();
            out.insert(Key::Unallocated, rows[t + 1].unallocated_before);
            out.retain(|_, amount| !amount.is_zero());
            out
        };
        for (t, tier) in r.model.tiers.iter().enumerate() {
            for d in &r.model.dimensions {
                let g = grid(&r, tier, Axis::Object, Some(Axis::Dimension(d.id.clone())));
                assert_eq!(margin(&g, true), of_tier(t), "seed {seed} {}", tier.id);
                let mut values: BTreeMap<Key, Decimal> = by_value
                    .iter()
                    .filter(|((of, _), _)| *of == d.id)
                    .map(|((_, key), amount)| (key.clone(), *amount))
                    .collect();
                values.retain(|_, amount| !amount.is_zero());
                assert_eq!(
                    margin(&g, false),
                    values,
                    "seed {seed} {} {}",
                    tier.id,
                    d.id
                );

                let mut traced: BTreeMap<(Key, Key), Decimal> = BTreeMap::new();
                for id in tier_costs(&[&r], &tier.id).into_keys() {
                    for l in trace(&r, &TraceTarget::Object(id.clone())).unwrap().lines {
                        let lines = &r.batches[l.batch as usize].batch.lines;
                        let key = match fold(lines.dimension(&d.id, l.line as usize)).as_str() {
                            "" => Key::None,
                            v => Key::Value(v.into()),
                        };
                        *traced.entry((Key::Value(id.clone()), key)).or_default() += l.share;
                    }
                }
                let cells: BTreeSet<&(Key, Key)> = traced
                    .keys()
                    .chain(g.keys().filter(|(row, _)| *row != Key::Unallocated))
                    .collect();
                for cell in cells {
                    let zero = Decimal::ZERO;
                    let (a, b) = (
                        g.get(cell).unwrap_or(&zero),
                        traced.get(cell).unwrap_or(&zero),
                    );
                    assert!(
                        (*a - *b).abs() < "0.000001".parse().unwrap(),
                        "seed {seed} {} {cell:?}: breakdown {a}, trace {b}",
                        tier.id
                    );
                    crossed += 1;
                    let mut question = Analysis::new(&tier.id, vec![Axis::Object]);
                    question.columns = Some(Axis::Dimension(d.id.clone()));
                    let at = [
                        (Axis::Object, cell.0.clone()),
                        (Axis::Dimension(d.id.clone()), cell.1.clone()),
                    ];
                    let lines = pivot_lines(&[&r], &question, &at).unwrap();
                    let sum: Decimal = lines.iter().map(|(_, l)| l.share).sum();
                    assert!(
                        (*a - sum).abs() < "0.000001".parse().unwrap(),
                        "seed {seed} {} {cell:?}: breakdown {a}, lines {sum}",
                        tier.id
                    );
                }
            }
            for (e, earlier) in r.model.tiers[..t].iter().enumerate() {
                let through = Axis::Through(earlier.id.clone());
                let g = grid(&r, tier, through, Some(Axis::Object));
                assert_eq!(margin(&g, true), of_tier(e), "seed {seed} {}", tier.id);
                assert_eq!(margin(&g, false), of_tier(t), "seed {seed} {}", tier.id);
            }
        }
        let _ = case;
    }
    assert!(crossed > 5_000, "{crossed}");
}

#[test]
fn the_order_of_imports_changes_no_breakdown() {
    let view = |r: &Run| {
        let last = r.model.tiers.last().unwrap();
        let d = &r.model.dimensions[0].id;
        grid(r, last, Axis::Object, Some(Axis::Dimension(d.clone())))
    };
    assert_eq!(moved_by_order(16_000_000, 2000, view), Vec::<u64>::new());
}

#[test]
#[ignore = "prints one case: SEED=n cargo test --test oracle show -- --ignored --nocapture"]
fn show() {
    let seed = std::env::var("SEED").unwrap().parse().unwrap();
    let case = case(seed);
    let model = &case.laid.model;
    for r in &model.assignment_rules {
        println!("{r:?}");
    }
    for r in &model.allocation_rules {
        println!("{r:?}");
    }
    for o in model.objects.values() {
        println!(
            "{} {:?} {:?} {}",
            o.id, o.parent, o.dimensions, o.pass_through
        );
    }
    println!("{:?}\n{:?}", case.laid.metrics, case.scales);
    match run(&case.state, &case.key) {
        Ok(r) => println!(
            "{:?}\n{:#?}\n{:#?}",
            r.warnings,
            object_costs(&[&r]),
            unallocated_table(&[&r])
        ),
        Err(e) => println!("{e}"),
    }
}
