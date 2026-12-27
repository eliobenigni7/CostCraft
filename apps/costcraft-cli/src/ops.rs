//! What the commands and the MCP tools share: runs, and reports with exact figures.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use costcraft_core::*;
use serde::{Deserialize, Serialize};

pub type Fail = Box<dyn std::error::Error>;
pub type Res<T> = Result<T, Fail>;

/// Ten years. Each period is a full calculation, so a mistyped year must not run for hours.
const MAX_PERIODS: usize = 120;

#[derive(Debug, Clone, clap::Args, Deserialize)]
pub struct RunArgs {
    /// Version to run, such as actuals or a budget
    #[arg(long, default_value = "actuals")]
    #[serde(default = "actuals")]
    pub version: Id,
    /// Period to run, such as 2026-03
    #[arg(long)]
    pub period: Period,
    /// Last period of a range that starts at --period; figures are added up
    #[arg(long)]
    pub to: Option<Period>,
    /// Scenario laid over the version
    #[arg(long)]
    pub scenario: Option<Id>,
}

fn actuals() -> Id {
    "actuals".into()
}

/// What the second run of a comparison changes with respect to the first.
#[derive(Debug, Clone, clap::Args, Deserialize)]
#[group(required = true, multiple = true)]
pub struct WithArgs {
    /// Version to compare with
    #[arg(long)]
    pub with_version: Option<Id>,
    /// Scenario to compare with
    #[arg(long)]
    pub with_scenario: Option<Id>,
    /// Period to compare with
    #[arg(long)]
    pub with_period: Option<Period>,
    /// Last period of the range that starts at --with-period
    #[arg(long, requires = "with_period")]
    pub with_to: Option<Period>,
}

impl WithArgs {
    pub fn over(&self, base: &RunArgs) -> Res<RunArgs> {
        if self.with_version.is_none() && self.with_scenario.is_none() && self.with_period.is_none()
        {
            return Err("name a version, a scenario or a period to compare with".into());
        }
        Ok(RunArgs {
            version: self.with_version.as_ref().unwrap_or(&base.version).clone(),
            period: self.with_period.unwrap_or(base.period),
            to: if self.with_period.is_some() {
                self.with_to
            } else {
                base.to
            },
            // A scenario belongs to one version, so another version starts without it.
            scenario: match (&self.with_scenario, &self.with_version) {
                (Some(scenario), _) => Some(scenario.clone()),
                (None, Some(_)) => None,
                (None, None) => base.scenario.clone(),
            },
        })
    }
}

pub fn run_all(state: &State, args: &RunArgs) -> Res<Vec<Run>> {
    let last = args.to.unwrap_or(args.period);
    if last < args.period {
        return Err(format!("{last} comes before {}", args.period).into());
    }
    let periods: Vec<Period> = std::iter::successors(Some(args.period), |p| Some(p.next()))
        .take_while(|p| *p <= last)
        .take(MAX_PERIODS + 1)
        .collect();
    if periods.len() > MAX_PERIODS {
        return Err(format!("a range covers at most {MAX_PERIODS} periods").into());
    }
    let mut runs = Vec::new();
    for period in periods {
        let key = RunKey {
            version: args.version.clone(),
            period,
            scenario: args.scenario.clone(),
        };
        runs.push(run(state, &key).map_err(|e| format!("{} {period}: {e}", args.version))?);
    }
    Ok(runs)
}

/// A question about the cost of a tier, as the command line and agents write it.
#[derive(Debug, Clone, clap::Args, Deserialize)]
pub struct BreakdownArgs {
    /// Tier whose cost is broken down
    pub tier: Id,
    /// Levels of rows, outermost first, such as object,dimension:vendor
    #[arg(long, value_delimiter = ',', default_value = "object")]
    #[serde(default = "objects")]
    pub rows: Vec<Axis>,
    /// What the columns are, such as period
    #[arg(long)]
    pub columns: Option<Axis>,
    /// Keep only this, such as "dimension:vendor=Example Cloud"; repeat it for more values.
    /// Cost objects and categories go by id, and nothing after = is what has no value
    #[arg(long = "where", value_name = "WHAT=VALUE")]
    #[serde(default, rename = "where")]
    pub keep: Vec<String>,
    /// Leave this out, written like --where
    #[arg(long, value_name = "WHAT=VALUE")]
    #[serde(default)]
    pub except: Vec<String>,
    /// everything, allocated or unallocated
    #[arg(long, default_value = "everything", value_parser = word::<Include>)]
    #[serde(default)]
    pub include: Include,
    /// Most members to tell apart at each level; the rest are added together
    #[arg(long)]
    pub top: Option<u32>,
    /// value, change or name
    #[arg(long, default_value = "value", value_parser = word::<SortBy>)]
    #[serde(default)]
    pub sort: SortBy,
    /// Compare with version:ID, previous_periods or previous_year
    #[arg(long)]
    pub against: Option<String>,
    /// amounts, share_of_row or share_of_column
    #[arg(long, default_value = "amounts", value_parser = word::<Show>)]
    #[serde(default)]
    pub show: Show,
}

fn objects() -> Vec<Axis> {
    vec![Axis::Object]
}

/// One of the words the file format uses, with a hyphen or an underscore.
fn word<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_value(text.replace('-', "_").into()).map_err(|e| e.to_string())
}

impl BreakdownArgs {
    pub fn report(&self, model: &Model) -> Res<Report> {
        let mut analysis = Analysis::new(&self.tier, self.rows.clone());
        analysis.columns = self.columns.clone();
        analysis.include = self.include;
        analysis.top = self.top;
        analysis.sort = self.sort;
        for (texts, except) in [(&self.keep, false), (&self.except, true)] {
            for text in texts {
                let (axis, value) = text
                    .split_once('=')
                    .ok_or_else(|| format!("\"{text}\" is not WHAT=VALUE"))?;
                let axis: Axis = axis.parse()?;
                let is_object = matches!(axis, Axis::Object | Axis::Group | Axis::Through(_));
                if is_object && !value.is_empty() && !model.objects.contains_key(value) {
                    return Err(format!("cost object \"{value}\" does not exist").into());
                }
                if axis == Axis::Object && model.parents().contains(value) {
                    return Err(format!(
                        "\"{value}\" is the sum of the cost objects below it; write group={value} \
                         for a topmost parent"
                    )
                    .into());
                }
                if axis == Axis::Reason && !value.is_empty() {
                    word::<Reason>(value)?;
                }
                let key = match value {
                    "" => Key::None,
                    value => Key::Value(value.into()),
                };
                let filters = &mut analysis.filters;
                match filters
                    .iter_mut()
                    .find(|f| f.axis == axis && f.except == except)
                {
                    Some(filter) => filter.keys.push(key),
                    None => filters.push(Filter {
                        axis,
                        keys: vec![key],
                        except,
                    }),
                }
            }
        }
        let against = match self.against.as_deref() {
            None => None,
            Some(text) => Some(match text.split_once(':') {
                Some(("version", id)) => Against::Version(id.into()),
                _ => word(text)?,
            }),
        };
        Ok(Report {
            id: "breakdown".into(),
            name: "Breakdown".into(),
            note: String::new(),
            analysis,
            against,
            chart: Chart::Auto,
            show: self.show,
        })
    }
}

/// An id for a report with this name that no report has.
pub fn free_id(state: &State, name: &str) -> Id {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let base = match words.join("-") {
        id if id.is_empty() => "report".to_string(),
        id => id,
    };
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !state.reports.iter().any(|r| r.id == *id))
        .expect("there is always a next number")
}

pub fn saved<'a>(state: &'a State, id: &str) -> Res<&'a Report> {
    let found = state.reports.iter().find(|r| r.id == id);
    found.ok_or_else(|| format!("report \"{id}\" does not exist").into())
}

/// Reads a report for these runs, and calculates the other side when it compares.
pub fn answer(state: &State, runs: &[Run], report: &Report) -> Res<Answer> {
    let keys: Vec<RunKey> = runs.iter().map(|r| r.key.clone()).collect();
    let other = report.against.as_ref().map_or(vec![], |a| a.keys(&keys));
    let other = other
        .iter()
        .map(|key| run(state, key))
        .collect::<Result<Vec<Run>, Error>>()?;
    Ok(report.answer(state, &refs(runs), &refs(&other))?)
}

/// A report's figures without what only a chart needs.
#[derive(Debug, Serialize)]
pub struct Figures<'a> {
    /// The question, in the form that `put_report` takes.
    pub report: &'a Report,
    pub about: &'a str,
    pub currency: &'a str,
    pub filters: &'a [String],
    pub notes: &'a [String],
    pub levels: &'a [String],
    pub columns: Vec<String>,
    pub rows: Vec<FigureRow<'a>>,
    pub totals: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct FigureRow<'a> {
    pub depth: usize,
    pub name: &'a str,
    pub key: &'a Key,
    /// The rows below it are parts of it.
    pub is_parent: bool,
    /// One for each column. Amounts are text; shares are fractions of 1.
    pub figures: Vec<serde_json::Value>,
}

pub fn figures(answer: &Answer) -> Figures<'_> {
    let values = |cells: &[Decimal]| -> Vec<serde_json::Value> {
        let value = |f| match f {
            Figure::Amount(a) | Figure::Change(a) => serde_json::json!(a),
            Figure::Share(s) | Figure::Growth(s) => serde_json::json!(s),
        };
        answer.figures(cells).into_iter().map(value).collect()
    };
    Figures {
        report: &answer.report,
        about: &answer.about,
        currency: &answer.currency,
        filters: &answer.filters,
        notes: &answer.notes,
        levels: &answer.levels,
        columns: answer.columns(),
        rows: answer
            .pivot
            .rows
            .iter()
            .map(|r| FigureRow {
                depth: r.depth,
                name: &r.member.name,
                key: &r.member.key,
                is_parent: r.is_parent,
                figures: values(&r.cells),
            })
            .collect(),
        totals: values(&answer.pivot.totals),
    }
}

#[derive(Debug, Serialize)]
pub struct SavedReport {
    #[serde(flatten)]
    pub report: Report,
    /// Why it cannot be read as things are.
    pub problems: Vec<String>,
}

pub fn reports(state: &State) -> Vec<SavedReport> {
    let saved = |report: &Report| SavedReport {
        report: report.clone(),
        problems: report.problems(state),
    };
    state.reports.iter().map(saved).collect()
}

/// What a report was calculated from.
#[derive(Debug, Serialize)]
pub struct Basis {
    pub version: Id,
    pub scenario: Option<Id>,
    pub periods: Vec<Period>,
    pub currency: String,
    #[serde(skip)]
    pub decimals: u8,
    pub ledger_lines: usize,
    pub ledger_total: Decimal,
}

/// `runs` is never empty: [`run_all`] calculates at least one period.
fn basis(runs: &[&Run]) -> Basis {
    let newest = runs[runs.len() - 1];
    Basis {
        version: newest.key.version.clone(),
        scenario: newest.key.scenario.clone(),
        periods: runs.iter().map(|r| r.key.period).collect(),
        currency: newest.model.settings.currency.clone(),
        decimals: newest.model.settings.decimals,
        ledger_lines: runs
            .iter()
            .flat_map(|r| &r.batches)
            .map(|b| b.batch.lines.len())
            .sum(),
        ledger_total: ledger_total(runs),
    }
}

#[derive(Debug, Serialize)]
pub struct RunReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub reconciles: bool,
    /// What does not reconcile. Empty when everything does.
    pub problems: Vec<String>,
    pub tiers: Vec<TierRow>,
    pub unallocated: BTreeMap<Reason, Decimal>,
    pub warnings: Vec<WarningRow>,
}

#[derive(Debug, Serialize)]
pub struct WarningRow {
    pub period: Period,
    pub rule: Id,
    pub rule_name: String,
    pub object: Option<Id>,
    pub reason: Reason,
    /// Cost objects without a driver value.
    pub missing: Vec<Id>,
    pub detail: String,
}

fn warnings(run: &Run) -> impl Iterator<Item = (RuleRef, WarningRow)> {
    let id = |o: u32| run.objects[o as usize].id.clone();
    run.warnings.iter().map(move |w| {
        let rule = RuleRef::Allocation(w.rule);
        let row = WarningRow {
            period: run.key.period,
            rule: run.rule_id(rule).into(),
            rule_name: run.rule_name(rule).into(),
            object: w.object.map(id),
            reason: w.reason,
            missing: w.missing.iter().map(|o| id(*o)).collect(),
            detail: w.detail.clone(),
        };
        (rule, row)
    })
}

fn problems(runs: &[&Run]) -> Vec<String> {
    let total = ledger_total(runs);
    let tiers = reconciliation(runs).into_iter().skip(1).filter_map(|r| {
        let sum = r.arrived + r.unallocated_before + r.without_tier;
        (sum != total).then(|| format!("tier \"{}\" adds up to {sum}, not {total}", r.name))
    });
    runs.iter()
        .flat_map(|r| {
            r.check()
                .into_iter()
                .map(|p| format!("{}: {p}", r.key.period))
        })
        .chain(tiers)
        .collect()
}

fn by_reason(runs: &[&Run]) -> BTreeMap<Reason, Decimal> {
    let mut out = BTreeMap::new();
    for item in runs.iter().flat_map(|r| &r.unallocated) {
        *out.entry(item.reason).or_default() += item.amount;
    }
    out
}

pub fn run_report(runs: &[&Run]) -> RunReport {
    let problems = problems(runs);
    let warnings = runs.iter().flat_map(|r| warnings(r)).map(|(_, row)| row);
    RunReport {
        basis: basis(runs),
        reconciles: problems.is_empty(),
        problems,
        tiers: reconciliation(runs),
        unallocated: by_reason(runs),
        warnings: warnings.collect(),
    }
}

#[derive(Debug, Serialize)]
pub struct TierReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub tier: Id,
    pub name: String,
    pub unallocated_before: Decimal,
    /// The ledger total of periods closed with a model that had no such tier.
    pub without_tier: Decimal,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average: Option<Average>,
    pub objects: Vec<TierObject>,
}

#[derive(Debug, Serialize)]
pub struct TierObject {
    #[serde(flatten)]
    pub row: ObjectRow,
    pub net: Decimal,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
}

/// Cost for one unit of a metric. Absent values are unknown, not zero.
#[derive(Debug, Serialize)]
pub struct Unit {
    pub quantity: Option<Decimal>,
    pub unit_cost: Option<Decimal>,
}

#[derive(Debug, Serialize)]
pub struct Average {
    pub metric: Id,
    pub metric_name: String,
    #[serde(flatten)]
    pub unit: Unit,
    /// Cost objects without a value, whose cost is not in the average.
    pub objects_left_out: usize,
}

fn unit(cost: Decimal, quantity: Option<Decimal>) -> Unit {
    Unit {
        quantity,
        unit_cost: quantity
            .filter(|q| *q > Decimal::ZERO)
            .and_then(|q| cost.mul_div(Decimal::ONE, q)),
    }
}

pub fn tier_report(state: &State, runs: &[&Run], tier: &str, per: Option<&str>) -> Res<TierReport> {
    let model = &runs[runs.len() - 1].model;
    let Some(found) = model.tiers.iter().find(|t| t.id == tier) else {
        let known: Vec<&str> = model.tiers.iter().map(|t| t.id.as_str()).collect();
        return Err(format!("tier \"{tier}\" does not exist; use {}", known.join(", ")).into());
    };
    let rows = tier_table(runs, tier);
    let mut objects: Vec<TierObject> = rows
        .iter()
        .map(|row| TierObject {
            row: row.clone(),
            net: row.cost.net(),
            unit: None,
        })
        .collect();
    let mut average = None;
    if let Some(id) = per {
        let metric = model
            .metrics
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("metric \"{id}\" does not exist"))?;
        if metric.pair {
            return Err(format!(
                "metric \"{id}\" is about pairs of cost objects, so it gives no unit cost"
            )
            .into());
        }
        let values = quantities(state, runs, id, tier)?;
        let quantity = |row: &ObjectRow| values.get(&row.id).copied().flatten();
        let real = |row: &&ObjectRow| !row.is_parent && !row.pass_through;
        for (at, row) in rows.iter().enumerate() {
            let leaves: Vec<&ObjectRow> = std::iter::once(row)
                .chain(rows[at + 1..].iter().take_while(|r| r.depth > row.depth))
                .filter(real)
                .collect();
            let cost = leaves.iter().map(|r| r.cost.net()).sum();
            let sum = leaves
                .iter()
                .map(|r| quantity(r))
                .try_fold(Decimal::ZERO, |sum, q| q.map(|q| sum + q))
                .filter(|_| !leaves.is_empty());
            objects[at].unit = Some(unit(cost, sum));
        }
        let (known, unknown): (Vec<_>, Vec<_>) = rows
            .iter()
            .filter(real)
            .partition(|r| quantity(r).is_some());
        average = Some(Average {
            metric: metric.id.clone(),
            metric_name: metric.name.clone(),
            unit: unit(
                known.iter().map(|r| r.cost.net()).sum(),
                (!known.is_empty()).then(|| known.iter().filter_map(|r| quantity(r)).sum()),
            ),
            objects_left_out: unknown.len(),
        });
    }
    let rest = reconciliation(runs)
        .into_iter()
        .find(|r| r.tier.as_deref() == Some(tier))
        .expect("the tier is in the newest model");
    Ok(TierReport {
        basis: basis(runs),
        tier: found.id.clone(),
        name: found.name.clone(),
        unallocated_before: rest.unallocated_before,
        without_tier: rest.without_tier,
        average,
        objects,
    })
}

/// Metric values of the objects of a tier, added up over the runs in which they were in it. An
/// object without a value in one of them is unknown.
fn quantities(
    state: &State,
    runs: &[&Run],
    metric: &str,
    tier: &str,
) -> Res<BTreeMap<Id, Option<Decimal>>> {
    let mut out: BTreeMap<Id, Option<Decimal>> = BTreeMap::new();
    for run in runs {
        let key = MetricKey {
            metric: metric.into(),
            version: run.key.version.clone(),
            period: run.key.period,
        };
        let table = match &run.key.scenario {
            Some(id) => state
                .with_scenario(id, run.key.period)?
                .0
                .metrics
                .remove(&key),
            None => state.metrics.get(&key).cloned(),
        };
        for object in &run.objects {
            if run.model.tiers[object.tier].id != tier {
                continue;
            }
            let value = table
                .as_ref()
                .and_then(|t| t.get(&(object.id.clone(), None)));
            let sum = out.entry(object.id.clone()).or_insert(Some(Decimal::ZERO));
            *sum = sum.zip(value).map(|(a, b)| a + *b);
        }
    }
    Ok(out)
}

#[derive(Debug, Serialize)]
pub struct UnallocatedReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub total: Decimal,
    pub rows: Vec<UnallocatedRow>,
}

pub fn unallocated_report(runs: &[&Run]) -> UnallocatedReport {
    let rows = unallocated_table(runs);
    UnallocatedReport {
        basis: basis(runs),
        total: rows.iter().map(|r| r.amount).sum(),
        rows,
    }
}

#[derive(Debug, Serialize)]
pub struct RuleReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub rules: Vec<RuleRow>,
}

pub fn rule_report(runs: &[&Run]) -> RuleReport {
    RuleReport {
        basis: basis(runs),
        rules: rule_table(runs),
    }
}

#[derive(Debug, Serialize)]
pub struct MoveReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub moves: Vec<MoveRow>,
}

pub fn move_report(runs: &[&Run]) -> MoveReport {
    MoveReport {
        basis: basis(runs),
        moves: moves(runs),
    }
}

#[derive(Debug, Serialize)]
pub struct CompareReport {
    pub a: Basis,
    pub b: Basis,
    pub rows: Vec<Difference>,
}

#[derive(Debug, Serialize)]
pub struct Difference {
    #[serde(flatten)]
    pub row: CompareRow,
    pub delta: Decimal,
}

pub fn compare_report(a: &[&Run], b: &[&Run]) -> CompareReport {
    CompareReport {
        a: basis(a),
        b: basis(b),
        rows: compare(a, b)
            .into_iter()
            .map(|row| Difference {
                delta: row.delta(),
                row,
            })
            .collect(),
    }
}

/// What a list of commands would do, or did.
#[derive(Debug, Serialize)]
pub struct Effect {
    pub changes: Vec<String>,
    pub notices: Vec<String>,
    /// What would not reconcile afterwards.
    pub problems: Vec<String>,
    pub unallocated_before: BTreeMap<Reason, Decimal>,
    pub unallocated_after: BTreeMap<Reason, Decimal>,
    /// Only the figures that differ.
    #[serde(flatten)]
    pub figures: CompareReport,
}

/// Applies commands to a copy and runs it before and after. The document does not change.
pub fn effect(document: &Document, commands: Vec<Command>, args: &RunArgs) -> Res<Effect> {
    let changes = commands.iter().map(Command::describe).collect();
    let mut after = document.clone();
    let outcome = after.apply(commands, "", "", None)?;
    let before = run_all(document.state(), args).map_err(|e| format!("before the changes, {e}"))?;
    let after = run_all(after.state(), args).map_err(|e| format!("after the changes, {e}"))?;
    let (before, after) = (refs(&before), refs(&after));
    let mut figures = compare_report(&before, &after);
    figures.rows.retain(|r| !r.delta.is_zero());
    Ok(Effect {
        changes,
        notices: outcome.notices,
        problems: problems(&after),
        unallocated_before: by_reason(&before),
        unallocated_after: by_reason(&after),
        figures,
    })
}

pub fn refs(runs: &[Run]) -> Vec<&Run> {
    runs.iter().collect()
}

#[derive(Debug, Serialize)]
pub struct TraceReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub object: Id,
    pub object_name: String,
    /// Only what came from this cost object.
    pub from: Option<Id>,
    /// Only what came from the ledger or the tier before, not net of peers.
    pub arrived: bool,
    pub amount: Decimal,
    pub steps_total: usize,
    /// Nearest first, by period.
    pub steps: Vec<StepRow>,
    pub lines_total: usize,
    /// Largest share first.
    pub lines: Vec<LineRow>,
    /// Of the rules in the steps.
    pub warnings: Vec<WarningRow>,
}

#[derive(Debug, Serialize)]
pub struct StepRow {
    pub period: Period,
    pub from: Id,
    pub from_name: String,
    pub to: Id,
    pub to_name: String,
    pub rule: Id,
    pub rule_name: String,
    pub amount: Decimal,
    /// The driver value, percentage or amount of the target, and the whole it is a part of.
    pub weight: Decimal,
    pub weight_total: Decimal,
}

#[derive(Debug, Serialize)]
pub struct LineRow {
    pub period: Period,
    pub source: Id,
    pub file: String,
    pub row: u32,
    /// The whole line, in the reporting currency.
    pub amount: Decimal,
    /// The part of the line in the figure.
    pub share: Decimal,
    pub dimensions: BTreeMap<Id, String>,
}

/// Which cost of the object to explain.
pub enum Traced {
    /// What the object costs, net of its peers.
    Net,
    /// What arrived from the ledger or the tier before.
    Arrived,
    /// What one other object passed on to it.
    From(Id),
}

impl Traced {
    pub fn new(from: Option<Id>, arrived: bool) -> Traced {
        match from {
            Some(from) => Traced::From(from),
            None if arrived => Traced::Arrived,
            None => Traced::Net,
        }
    }
}

pub fn trace_report(runs: &[&Run], object: &str, what: Traced, limit: usize) -> Res<TraceReport> {
    let from = match &what {
        Traced::From(from) => Some(from.as_str()),
        _ => None,
    };
    let target = match &what {
        Traced::From(from) => TraceTarget::Move {
            from: from.clone(),
            to: object.into(),
        },
        Traced::Arrived => TraceTarget::Arrived(object.into()),
        Traced::Net => TraceTarget::Object(object.into()),
    };
    let mut report = TraceReport {
        basis: basis(runs),
        object: object.into(),
        object_name: String::new(),
        from: from.map(Into::into),
        arrived: matches!(what, Traced::Arrived),
        amount: Decimal::ZERO,
        steps_total: 0,
        steps: vec![],
        lines_total: 0,
        lines: vec![],
        warnings: vec![],
    };
    report.object_name = runs
        .iter()
        .rev()
        .find_map(|r| r.model.objects.get(object))
        .map_or(String::new(), |o| o.name.clone());
    for (at, found) in trace_all(runs, &target)? {
        let run = runs[at];
        let rules: BTreeSet<RuleRef> = found.steps.iter().map(|s| s.rule).collect();
        report.warnings.extend(
            warnings(run)
                .filter(|(rule, _)| rules.contains(rule))
                .map(|(_, row)| row),
        );
        report.amount += found.amount;
        report.steps_total += found.steps.len();
        let left = limit - report.steps.len();
        report.steps.extend(found.steps.iter().take(left).map(|s| {
            let id = |o: u32| run.objects[o as usize].id.clone();
            StepRow {
                period: run.key.period,
                from: id(s.from),
                from_name: run.object_name(s.from).into(),
                to: id(s.to),
                to_name: run.object_name(s.to).into(),
                rule: run.rule_id(s.rule).into(),
                rule_name: run.rule_name(s.rule).into(),
                amount: s.amount,
                weight: s.weight,
                weight_total: s.weight_total,
            }
        }));
        report.lines_total += found.lines.len();
        // Lines come largest first, so the largest over all runs are among the first of each.
        report.lines.extend(found.lines.iter().take(limit).map(|l| {
            let batch = &run.batches[l.batch as usize];
            let line = l.line as usize;
            let lines = &batch.batch.lines;
            LineRow {
                period: run.key.period,
                source: batch.batch.source.clone(),
                file: batch.batch.file_name.clone(),
                row: lines.rows[line],
                amount: batch.amount(line),
                share: l.share,
                dimensions: lines
                    .dimensions
                    .iter()
                    .map(|(id, column)| (id.clone(), column.get(line).to_string()))
                    .filter(|(_, value)| !value.is_empty())
                    .collect(),
            }
        }));
    }
    report
        .lines
        .sort_by_key(|l| std::cmp::Reverse(l.share.abs()));
    report.lines.truncate(limit);
    Ok(report)
}

#[derive(Debug, Serialize)]
pub struct ValuesReport {
    #[serde(flatten)]
    pub basis: Basis,
    pub dimension: Id,
    pub reason: Reason,
    pub amount: Decimal,
    /// Largest first.
    pub values: Vec<ValueRow>,
}

#[derive(Debug, Default, Serialize)]
pub struct ValueRow {
    /// Empty for lines without a value.
    pub value: String,
    pub lines: usize,
    pub amount: Decimal,
}

/// The values of a dimension behind the cost that stopped for a reason, compared as rules do.
pub fn ledger_values(runs: &[&Run], dimension: &str, reason: Reason) -> Res<ValuesReport> {
    let model = &runs[runs.len() - 1].model;
    if !model.dimensions.iter().any(|d| d.id == dimension) {
        let known: Vec<&str> = model.dimensions.iter().map(|d| d.id.as_str()).collect();
        return Err(format!(
            "dimension \"{dimension}\" does not exist; use {}",
            known.join(", ")
        )
        .into());
    }
    let mut values: BTreeMap<String, ValueRow> = BTreeMap::new();
    for run in runs {
        let places: BTreeSet<Option<&Id>> = run
            .unallocated
            .iter()
            .filter(|u| u.reason == reason)
            .map(|u| match run.cells[u.cell as usize].place {
                Place::Ledger => None,
                Place::Object(o) => Some(&run.objects[o as usize].id),
            })
            .collect();
        // ponytail: one trace per place, each reading every line; if a reason stops cost on
        // hundreds of objects of a large ledger, core needs a trace over many targets at once.
        let mut counted: HashSet<(u32, u32)> = HashSet::new();
        for place in places {
            let target = TraceTarget::Unallocated {
                object: place.cloned(),
                reason,
                rule: None,
                detail: None,
            };
            for line in trace(run, &target)?.lines {
                let lines = &run.batches[line.batch as usize].batch.lines;
                let value = lines.dimension(dimension, line.line as usize);
                let row = values.entry(fold(value)).or_default();
                if row.lines == 0 {
                    row.value = value.into();
                }
                row.lines += usize::from(counted.insert((line.batch, line.line)));
                row.amount += line.share;
            }
        }
    }
    let mut values: Vec<ValueRow> = values.into_values().collect();
    values.sort_by_key(|v| std::cmp::Reverse(v.amount.abs()));
    Ok(ValuesReport {
        basis: basis(runs),
        dimension: dimension.into(),
        reason,
        amount: values.iter().map(|v| v.amount).sum(),
        values,
    })
}

#[derive(Debug, Serialize)]
pub struct Info {
    pub settings: Settings,
    pub revision: u64,
    pub tiers: Vec<TierInfo>,
    pub counts: BTreeMap<&'static str, usize>,
    pub versions: Vec<VersionInfo>,
    pub imports: Vec<ImportInfo>,
    pub scenarios: Vec<ScenarioInfo>,
    /// Sources with a stored profile.
    pub sources: Vec<Id>,
}

#[derive(Debug, Serialize)]
pub struct TierInfo {
    pub id: Id,
    pub name: String,
    pub objects: usize,
}

#[derive(Debug, Serialize)]
pub struct VersionInfo {
    pub id: Id,
    pub name: String,
    pub periods: Vec<PeriodInfo>,
}

#[derive(Debug, Serialize)]
pub struct PeriodInfo {
    pub period: Period,
    pub ledger_lines: usize,
    pub closed: bool,
}

/// One import, by the id that `remove_batch` takes.
#[derive(Debug, Serialize)]
pub struct ImportInfo {
    pub id: Id,
    pub source: Id,
    pub version: Id,
    pub period: Period,
    pub file: String,
    pub ledger_lines: usize,
    /// Rows of the file left out with consent.
    pub left_out: usize,
}

#[derive(Debug, Serialize)]
pub struct ScenarioInfo {
    pub id: Id,
    pub name: String,
    pub version: Id,
    pub changes: usize,
}

pub fn info(document: &Document) -> Info {
    let state = document.state();
    let model = &state.model;
    let parents = model.parents();
    let lines = |version: &str, period: Option<Period>| {
        state
            .batches
            .iter()
            .filter(|b| b.version == version && period.is_none_or(|p| p == b.period))
            .map(|b| b.lines.len())
            .sum::<usize>()
    };
    Info {
        settings: model.settings.clone(),
        revision: document.revision(),
        tiers: model
            .tiers
            .iter()
            .map(|t| TierInfo {
                id: t.id.clone(),
                name: t.name.clone(),
                objects: model
                    .objects
                    .values()
                    .filter(|o| o.tier == t.id && !o.pass_through)
                    .filter(|o| !parents.contains(o.id.as_str()))
                    .count(),
            })
            .collect(),
        counts: BTreeMap::from([
            ("cost_objects", model.objects.len()),
            ("dimensions", model.dimensions.len()),
            ("metrics", model.metrics.len()),
            ("assignment_rules", model.assignment_rules.len()),
            ("allocation_rules", model.allocation_rules.len()),
            ("taxonomies", model.taxonomies.len()),
            ("reports", state.reports.len()),
            ("imports", state.batches.len()),
            (
                "ledger_lines",
                state.versions.iter().map(|v| lines(&v.id, None)).sum(),
            ),
        ]),
        versions: state
            .versions
            .iter()
            .map(|v| {
                let mut periods: BTreeSet<Period> = state.periods(&v.id).into_iter().collect();
                periods.extend(
                    state
                        .closings
                        .keys()
                        .filter(|(id, _)| *id == v.id)
                        .map(|(_, p)| p),
                );
                VersionInfo {
                    id: v.id.clone(),
                    name: v.name.clone(),
                    periods: periods
                        .into_iter()
                        .map(|period| PeriodInfo {
                            period,
                            ledger_lines: lines(&v.id, Some(period)),
                            closed: state.is_closed(&v.id, period),
                        })
                        .collect(),
                }
            })
            .collect(),
        imports: state
            .batches
            .iter()
            .map(|b| ImportInfo {
                id: b.id.clone(),
                source: b.source.clone(),
                version: b.version.clone(),
                period: b.period,
                file: b.file_name.clone(),
                ledger_lines: b.lines.len(),
                left_out: b.rejected.len(),
            })
            .collect(),
        scenarios: state
            .scenarios
            .iter()
            .map(|s| ScenarioInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                version: s.version.clone(),
                changes: s.changes.len(),
            })
            .collect(),
        sources: model.import_profiles.iter().map(|p| p.id.clone()).collect(),
    }
}
