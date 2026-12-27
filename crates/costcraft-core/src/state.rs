//! Everything in one client's file. Large parts are shared, so a copy for undo is cheap.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::{Id, id_problem};
use crate::{Command, Condition, Decimal, Error, Model, Period, Report};

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub model: Arc<Model>,
    pub versions: Vec<Version>,
    pub batches: Vec<Arc<Batch>>,
    pub metrics: BTreeMap<MetricKey, Arc<MetricTable>>,
    /// Units of the reporting currency for one unit of the foreign one.
    pub rates: BTreeMap<RateKey, Decimal>,
    pub closings: BTreeMap<(Id, Period), Closing>,
    pub scenarios: Vec<Scenario>,
    pub reports: Vec<Report>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricKey {
    pub metric: Id,
    pub version: Id,
    pub period: Period,
}

/// Values by cost object and, for pairs, by the second object: (team, Some(project)).
pub type MetricTable = BTreeMap<(Id, Option<Id>), Decimal>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateKey {
    pub version: Id,
    pub period: Period,
    pub currency: String,
}

/// A closed version and period. It always runs through the model as it was then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Closing {
    pub model: Arc<Model>,
    pub author: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: Id,
    pub name: String,
    /// The version it is laid over.
    pub version: Id,
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Command(Command),
    /// Raises or lowers matching ledger lines by a percentage, only inside the scenario.
    ScaleLedger {
        when: Condition,
        percent: Decimal,
    },
}

/// The ledger lines of one import for one version and period. Never altered once added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub id: Id,
    pub source: Id,
    pub version: Id,
    pub period: Period,
    pub file_name: String,
    /// Hash of the imported file, to recognise a repeated import.
    pub sha256: String,
    pub imported_at: String,
    pub author: String,
    /// Lines of the file left out with the user's consent.
    #[serde(default)]
    pub rejected: Vec<Reject>,
    #[serde(skip)]
    pub lines: Lines,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reject {
    /// Row in the source file, counting from 1.
    pub row: u32,
    pub reason: String,
}

/// Ledger lines stored by column.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lines {
    /// Row in the source file, counting from 1.
    pub rows: Vec<u32>,
    pub amounts: Vec<Decimal>,
    pub currencies: Column,
    pub dimensions: BTreeMap<Id, Column>,
}

/// Text values stored once each. Code 0 is always the empty value.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    values: Vec<String>,
    codes: Vec<u32>,
}

impl Default for Column {
    fn default() -> Self {
        Self {
            values: vec![String::new()],
            codes: vec![],
        }
    }
}

impl Column {
    pub fn values(&self) -> &[String] {
        &self.values
    }

    pub fn codes(&self) -> &[u32] {
        &self.codes
    }

    pub fn get(&self, line: usize) -> &str {
        self.codes
            .get(line)
            .map_or("", |c| &self.values[*c as usize])
    }
}

/// Fills a [`Column`], keeping the index of values already seen.
#[derive(Default)]
pub struct ColumnBuilder {
    column: Column,
    index: std::collections::HashMap<String, u32>,
}

impl ColumnBuilder {
    /// Adds a value, trimmed.
    pub fn push(&mut self, value: &str) {
        let value = value.trim();
        let code = if value.is_empty() {
            0
        } else if let Some(code) = self.index.get(value) {
            *code
        } else {
            let code = self.column.values.len() as u32;
            self.column.values.push(value.to_string());
            self.index.insert(value.to_string(), code);
            code
        };
        self.column.codes.push(code);
    }

    pub fn finish(self) -> Column {
        self.column
    }
}

impl Lines {
    pub fn len(&self) -> usize {
        self.amounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.amounts.is_empty()
    }

    pub fn dimension(&self, id: &str, line: usize) -> &str {
        self.dimensions.get(id).map_or("", |c| c.get(line))
    }

    fn consistent(&self) -> bool {
        let n = self.len();
        self.rows.len() == n
            && self.currencies.codes.len() == n
            && self.dimensions.values().all(|c| c.codes.len() == n)
    }
}

impl Batch {
    pub(crate) fn check_currencies(&self) -> Result<(), Error> {
        if self.lines.currencies.codes.contains(&0) {
            return Err(Error::invalid(format!(
                "import \"{}\" of {} has lines without a currency",
                self.file_name, self.period
            )));
        }
        Ok(())
    }
}

impl State {
    pub fn new(model: Model) -> Self {
        Self {
            model: Arc::new(model),
            versions: vec![Version {
                id: "actuals".into(),
                name: "Actuals".into(),
            }],
            batches: vec![],
            metrics: BTreeMap::new(),
            rates: BTreeMap::new(),
            closings: BTreeMap::new(),
            scenarios: vec![],
            reports: vec![],
        }
    }

    pub fn is_closed(&self, version: &str, period: Period) -> bool {
        self.closings.contains_key(&(version.to_string(), period))
    }

    /// The model a version and period run through: the current one, or the one kept at closing.
    pub fn model_for(&self, version: &str, period: Period) -> &Arc<Model> {
        self.closings
            .get(&(version.to_string(), period))
            .map_or(&self.model, |c| &c.model)
    }

    /// Periods that hold ledger lines or metrics for a version, in order.
    pub fn periods(&self, version: &str) -> Vec<Period> {
        let batches = self
            .batches
            .iter()
            .filter(|b| b.version == version)
            .map(|b| b.period);
        let metrics = self
            .metrics
            .keys()
            .filter(|k| k.version == version)
            .map(|k| k.period);
        batches
            .chain(metrics)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The state with a scenario's changes applied, and its ledger adjustments.
    ///
    /// The scenario starts from the model that the period runs through, closed or not.
    pub fn with_scenario(
        &self,
        id: &str,
        period: Period,
    ) -> Result<(State, Vec<(Condition, Decimal)>), Error> {
        let scenario = self
            .scenarios
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Error::NotFound(format!("scenario \"{id}\"")))?;
        let mut state = self.clone();
        state.model = self.model_for(&scenario.version, period).clone();
        state.closings.clear();
        let mut scales = Vec::new();
        for change in &scenario.changes {
            match change {
                Change::Command(command) => state.apply_one(command.clone(), "", "")?,
                Change::ScaleLedger { when, percent } => scales.push((when.clone(), *percent)),
            }
        }
        // Values of other periods may refer to objects that only another closed model has.
        let mut problems = state.model.problems();
        let here = |version: &str, p: Period| version == scenario.version && p == period;
        for (key, table) in state
            .metrics
            .iter()
            .filter(|(k, _)| here(&k.version, k.period))
        {
            problems.extend(metric_problems(&state.model, key, table));
        }
        for (key, rate) in state
            .rates
            .iter()
            .filter(|(k, _)| here(&k.version, k.period))
        {
            problems.extend(rate_problem(key, *rate));
        }
        for clause in scales.iter().flat_map(|(when, _)| &when.0) {
            if !state
                .model
                .dimensions
                .iter()
                .any(|d| d.id == clause.dimension)
            {
                problems.push(format!(
                    "scenario \"{}\" uses unknown dimension \"{}\"",
                    scenario.name, clause.dimension
                ));
            }
        }
        if problems.is_empty() {
            Ok((state, scales))
        } else {
            Err(Error::Invalid(problems))
        }
    }

    /// Problems that only a file can bring in: commands cannot create them, so they are looked
    /// for once, when it is opened.
    pub(crate) fn file_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for ((version, period), closing) in &self.closings {
            let problems = closing.model.problems();
            if closing.model.settings.currency != self.model.settings.currency {
                out.push(format!(
                    "closed {version} {period} reports in {}, not in {}",
                    closing.model.settings.currency, self.model.settings.currency
                ));
            }
            out.extend(
                problems
                    .into_iter()
                    .map(|p| format!("closed {version} {period}: {p}")),
            );
        }
        for batch in &self.batches {
            out.extend(batch.check_currencies().err().map(|e| e.to_string()));
        }
        out
    }

    /// Every broken rule of the state, in words.
    pub fn problems(&self) -> Vec<String> {
        let mut out = self.model.problems();
        let mut say = |message: String| out.push(message);
        let mut seen = BTreeSet::new();
        for version in &self.versions {
            if let Some(problem) = id_problem(&version.id) {
                say(format!("version id \"{}\" {problem}", version.id));
            }
            if !seen.insert(&version.id) {
                say(format!("two versions have the id \"{}\"", version.id));
            }
        }
        let has_version = |id: &str| self.versions.iter().any(|v| v.id == id);

        let mut ids = BTreeSet::new();
        for batch in &self.batches {
            let who = format!("import \"{}\" of {}", batch.file_name, batch.period);
            if !ids.insert(&batch.id) {
                say(format!("two imports have the id \"{}\"", batch.id));
            }
            if !has_version(&batch.version) {
                say(format!("{who} is in unknown version \"{}\"", batch.version));
            }
            if !batch.lines.consistent() {
                say(format!("{who} has columns of different lengths"));
            }
            let model = self.model_for(&batch.version, batch.period);
            for d in batch.lines.dimensions.keys() {
                if !model.dimensions.iter().any(|x| x.id == *d) {
                    say(format!("{who} uses unknown dimension \"{d}\""));
                }
            }
        }

        for (key, table) in &self.metrics {
            if !has_version(&key.version) {
                say(format!(
                    "metric \"{}\" of {} is in unknown version \"{}\"",
                    key.metric, key.period, key.version
                ));
            }
            let model = self.model_for(&key.version, key.period);
            metric_problems(model, key, table)
                .into_iter()
                .for_each(&mut say);
        }

        for (key, rate) in &self.rates {
            if !has_version(&key.version) {
                say(format!(
                    "a rate for {} is in unknown version \"{}\"",
                    key.currency, key.version
                ));
            }
            rate_problem(key, *rate).into_iter().for_each(&mut say);
        }
        for (version, period) in self.closings.keys() {
            if !has_version(version) {
                say(format!(
                    "closed period {period} is in unknown version \"{version}\""
                ));
            }
        }
        // A report about something that was removed says so when it is read: it holds nothing back.
        let mut seen = BTreeSet::new();
        for report in &self.reports {
            if let Some(problem) = id_problem(&report.id) {
                say(format!("report id \"{}\" {problem}", report.id));
            }
            if !seen.insert(&report.id) {
                say(format!("two reports have the id \"{}\"", report.id));
            }
            let problems = report.analysis.shape_problems().into_iter();
            for problem in problems.chain(report.against_problem()) {
                say(format!("report \"{}\": {problem}", report.name));
            }
        }
        let mut seen = BTreeSet::new();
        for scenario in &self.scenarios {
            if let Some(problem) = id_problem(&scenario.id) {
                say(format!("scenario id \"{}\" {problem}", scenario.id));
            }
            if !seen.insert(&scenario.id) {
                say(format!("two scenarios have the id \"{}\"", scenario.id));
            }
            if !has_version(&scenario.version) {
                say(format!(
                    "scenario \"{}\" is over an unknown version",
                    scenario.name
                ));
            }
            for change in &scenario.changes {
                match change {
                    Change::Command(c) if !c.allowed_in_scenario(&scenario.version) => {
                        say(format!(
                            "scenario \"{}\" cannot contain \"{}\"",
                            scenario.name,
                            c.describe()
                        ))
                    }
                    Change::ScaleLedger { percent, .. } if *percent < -Decimal::HUNDRED => {
                        say(format!(
                            "scenario \"{}\" lowers cost by over 100%",
                            scenario.name
                        ));
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

fn rate_problem(key: &RateKey, rate: Decimal) -> Option<String> {
    (rate <= Decimal::ZERO).then(|| {
        format!(
            "the rate for {} in {} must be positive",
            key.currency, key.period
        )
    })
}

fn metric_problems(model: &Model, key: &MetricKey, table: &MetricTable) -> Vec<String> {
    let who = format!("metric \"{}\" of {}", key.metric, key.period);
    let Some(metric) = model.metrics.iter().find(|m| m.id == key.metric) else {
        return vec![format!("{who} is not defined in the model")];
    };
    let mut out = Vec::new();
    let parents = model.parents();
    for (object, to) in table.keys() {
        if to.is_some() != metric.pair {
            let needs = if metric.pair {
                "needs"
            } else {
                "does not take"
            };
            out.push(format!(
                "{who} {needs} a second cost object (at \"{object}\")"
            ));
        }
        for id in [Some(object), to.as_ref()].into_iter().flatten() {
            if !model.objects.contains_key(id) {
                out.push(format!("{who} refers to unknown cost object \"{id}\""));
            } else if parents.contains(id.as_str()) {
                out.push(format!("{who} refers to parent \"{id}\""));
            }
        }
    }
    out
}
