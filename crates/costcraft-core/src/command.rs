//! Every change to a file is one of these, whether it comes from the app, the CLI or an agent.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    SetSettings {
        settings: Settings,
    },
    /// Puts replace the item with the same id or add it. `position` also moves it.
    PutTier {
        tier: Tier,
        #[serde(default)]
        position: Option<usize>,
    },
    RemoveTier {
        id: Id,
    },
    PutDimension {
        dimension: Dimension,
    },
    RemoveDimension {
        id: Id,
    },
    PutMetric {
        metric: Metric,
    },
    /// Also removes its values in open periods.
    RemoveMetric {
        id: Id,
    },
    PutObject {
        object: CostObject,
    },
    /// Also removes its metric values in open periods.
    RemoveObject {
        id: Id,
    },
    PutAssignmentRule {
        rule: AssignmentRule,
        #[serde(default)]
        position: Option<usize>,
    },
    RemoveAssignmentRule {
        id: Id,
    },
    PutAllocationRule {
        rule: AllocationRule,
        #[serde(default)]
        position: Option<usize>,
    },
    RemoveAllocationRule {
        id: Id,
    },
    PutTaxonomy {
        taxonomy: Taxonomy,
    },
    /// Also removes its labels from cost objects.
    RemoveTaxonomy {
        id: Id,
    },
    PutImportProfile {
        profile: ImportProfile,
    },
    RemoveImportProfile {
        id: Id,
    },
    PutVersion {
        version: Version,
    },
    RemoveVersion {
        id: Id,
    },
    /// No rate removes it.
    SetRate {
        version: Id,
        period: Period,
        currency: String,
        rate: Option<Decimal>,
    },
    /// `replace` drops the values not listed. A value that is absent becomes unknown.
    SetMetricValues {
        metric: Id,
        version: Id,
        period: Period,
        values: Vec<MetricValue>,
        #[serde(default)]
        replace: bool,
    },
    /// Built by an import, never read from text.
    #[serde(skip)]
    AddBatch {
        batch: Arc<Batch>,
    },
    RemoveBatch {
        id: Id,
    },
    ClosePeriod {
        version: Id,
        period: Period,
    },
    ReopenPeriod {
        version: Id,
        period: Period,
    },
    PutScenario {
        scenario: Scenario,
    },
    RemoveScenario {
        id: Id,
    },
    PutReport {
        report: Report,
        #[serde(default)]
        position: Option<usize>,
    },
    RemoveReport {
        id: Id,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricValue {
    pub object: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Id>,
    #[serde(default)]
    pub value: Option<Decimal>,
}

impl Command {
    /// A short sentence for the journal and for reviews.
    pub fn describe(&self) -> String {
        match self {
            Command::SetSettings { .. } => "Change the model settings".into(),
            Command::PutTier { tier, .. } => format!("Set tier \"{}\"", tier.name),
            Command::RemoveTier { id } => format!("Remove tier \"{id}\""),
            Command::PutDimension { dimension } => format!("Set dimension \"{}\"", dimension.name),
            Command::RemoveDimension { id } => format!("Remove dimension \"{id}\""),
            Command::PutMetric { metric } => format!("Set metric \"{}\"", metric.name),
            Command::RemoveMetric { id } => format!("Remove metric \"{id}\""),
            Command::PutObject { object } => format!("Set cost object \"{}\"", object.name),
            Command::RemoveObject { id } => format!("Remove cost object \"{id}\""),
            Command::PutAssignmentRule { rule, .. } => {
                format!("Set assignment rule \"{}\"", rule.name)
            }
            Command::RemoveAssignmentRule { id } => format!("Remove assignment rule \"{id}\""),
            Command::PutAllocationRule { rule, .. } => {
                format!("Set allocation rule \"{}\"", rule.name)
            }
            Command::RemoveAllocationRule { id } => format!("Remove allocation rule \"{id}\""),
            Command::PutTaxonomy { taxonomy } => format!("Set taxonomy \"{}\"", taxonomy.name),
            Command::RemoveTaxonomy { id } => format!("Remove taxonomy \"{id}\""),
            Command::PutImportProfile { profile } => format!("Set source \"{}\"", profile.id),
            Command::RemoveImportProfile { id } => format!("Remove source \"{id}\""),
            Command::PutVersion { version } => format!("Set version \"{}\"", version.name),
            Command::RemoveVersion { id } => format!("Remove version \"{id}\""),
            Command::SetRate {
                version,
                period,
                currency,
                rate,
            } => match rate {
                Some(rate) => format!("Set {currency} at {rate} in {version} {period}"),
                None => format!("Remove the {currency} rate of {version} {period}"),
            },
            Command::SetMetricValues {
                metric,
                version,
                period,
                values,
                ..
            } => {
                format!(
                    "Set {} values of \"{metric}\" in {version} {period}",
                    values.len()
                )
            }
            Command::AddBatch { batch } => format!(
                "Import {} lines of \"{}\" into {} {}",
                batch.lines.len(),
                batch.file_name,
                batch.version,
                batch.period
            ),
            Command::RemoveBatch { id } => format!("Remove import \"{id}\""),
            Command::ClosePeriod { version, period } => format!("Close {version} {period}"),
            Command::ReopenPeriod { version, period } => format!("Reopen {version} {period}"),
            Command::PutScenario { scenario } => format!("Set scenario \"{}\"", scenario.name),
            Command::RemoveScenario { id } => format!("Remove scenario \"{id}\""),
            Command::PutReport { report, .. } => format!("Set report \"{}\"", report.name),
            Command::RemoveReport { id } => format!("Remove report \"{id}\""),
        }
    }

    /// Scenarios change the model and the metrics or rates of their own version, nothing else.
    pub fn allowed_in_scenario(&self, base: &str) -> bool {
        match self {
            Command::SetRate { version, .. } | Command::SetMetricValues { version, .. } => {
                version == base
            }
            _ => self.changes_model(),
        }
    }

    /// True for changes that only touch the model.
    fn changes_model(&self) -> bool {
        !matches!(
            self,
            Command::PutVersion { .. }
                | Command::RemoveVersion { .. }
                | Command::SetRate { .. }
                | Command::SetMetricValues { .. }
                | Command::AddBatch { .. }
                | Command::RemoveBatch { .. }
                | Command::ClosePeriod { .. }
                | Command::ReopenPeriod { .. }
                | Command::PutScenario { .. }
                | Command::RemoveScenario { .. }
                | Command::PutReport { .. }
                | Command::RemoveReport { .. }
        )
    }
}

/// Replaces the item with the same id or appends it, then moves it if asked.
fn put<T>(list: &mut Vec<T>, item: T, position: Option<usize>, same: impl Fn(&T, &T) -> bool) {
    let old = list.iter().position(|x| same(x, &item));
    match (old, position) {
        (Some(at), None) => list[at] = item,
        (None, None) => list.push(item),
        (old, Some(to)) => {
            if let Some(at) = old {
                list.remove(at);
            }
            list.insert(to.min(list.len()), item);
        }
    }
}

fn remove<T>(
    list: &mut Vec<T>,
    kind: &str,
    id: &str,
    same: impl Fn(&T) -> bool,
) -> Result<(), Error> {
    let at = list
        .iter()
        .position(same)
        .ok_or_else(|| Error::NotFound(format!("{kind} \"{id}\"")))?;
    list.remove(at);
    Ok(())
}

impl State {
    fn open(&self, version: &str, period: Period) -> Result<(), Error> {
        if self.is_closed(version, period) {
            return Err(Error::invalid(format!(
                "{version} {period} is closed; reopen it first"
            )));
        }
        Ok(())
    }

    /// Edits metric tables of open periods that still hold a matching value.
    fn drop_metric_values(&mut self, gone: impl Fn(&(Id, Option<Id>)) -> bool) {
        let closings = &self.closings;
        for (key, table) in &mut self.metrics {
            let open = !closings.contains_key(&(key.version.clone(), key.period));
            if open && table.keys().any(&gone) {
                Arc::make_mut(table).retain(|k, _| !gone(k));
            }
        }
        self.metrics.retain(|_, table| !table.is_empty());
    }

    /// Applies one command without checking the result: the caller validates the whole.
    pub(crate) fn apply_one(
        &mut self,
        command: Command,
        author: &str,
        at: &str,
    ) -> Result<(), Error> {
        // Copied only when it is shared and only by commands that change it.
        macro_rules! model {
            () => {
                Arc::make_mut(&mut self.model)
            };
        }
        match command {
            Command::SetSettings { settings } => {
                let used =
                    !(self.batches.is_empty() && self.rates.is_empty() && self.closings.is_empty());
                if used && settings.currency != self.model.settings.currency {
                    return Err(Error::invalid(
                        "the reporting currency cannot change once the file holds ledger lines or \
                         rates: they were entered against it",
                    ));
                }
                model!().settings = settings;
            }
            Command::PutTier { tier, position } => {
                put(&mut model!().tiers, tier, position, |a, b| a.id == b.id);
            }
            Command::RemoveTier { id } => {
                remove(&mut model!().tiers, "tier", &id, |t| t.id == id)?;
            }
            Command::PutDimension { dimension } => {
                put(&mut model!().dimensions, dimension, None, |a, b| {
                    a.id == b.id
                });
            }
            Command::RemoveDimension { id } => {
                remove(&mut model!().dimensions, "dimension", &id, |d| d.id == id)?;
            }
            Command::PutMetric { metric } => {
                put(&mut model!().metrics, metric, None, |a, b| a.id == b.id);
            }
            Command::RemoveMetric { id } => {
                remove(&mut model!().metrics, "metric", &id, |m| m.id == id)?;
                let closings = &self.closings;
                self.metrics.retain(|k, _| {
                    k.metric != id || closings.contains_key(&(k.version.clone(), k.period))
                });
            }
            Command::PutObject { object } => {
                model!().objects.insert(object.id.clone(), object);
            }
            Command::RemoveObject { id } => {
                if model!().objects.remove(&id).is_none() {
                    return Err(Error::NotFound(format!("cost object \"{id}\"")));
                }
                self.drop_metric_values(|(a, b)| *a == id || b.as_ref() == Some(&id));
            }
            Command::PutAssignmentRule { rule, position } => {
                put(&mut model!().assignment_rules, rule, position, |a, b| {
                    a.id == b.id
                });
            }
            Command::RemoveAssignmentRule { id } => {
                remove(
                    &mut model!().assignment_rules,
                    "assignment rule",
                    &id,
                    |r| r.id == id,
                )?;
            }
            Command::PutAllocationRule { rule, position } => {
                put(&mut model!().allocation_rules, rule, position, |a, b| {
                    a.id == b.id
                });
            }
            Command::RemoveAllocationRule { id } => {
                remove(
                    &mut model!().allocation_rules,
                    "allocation rule",
                    &id,
                    |r| r.id == id,
                )?;
            }
            Command::PutTaxonomy { taxonomy } => {
                put(&mut model!().taxonomies, taxonomy, None, |a, b| {
                    a.id == b.id
                });
            }
            Command::RemoveTaxonomy { id } => {
                let model = model!();
                remove(&mut model.taxonomies, "taxonomy", &id, |t| t.id == id)?;
                for object in model.objects.values_mut() {
                    object.categories.remove(&id);
                }
            }
            Command::PutImportProfile { profile } => {
                put(&mut model!().import_profiles, profile, None, |a, b| {
                    a.id == b.id
                });
            }
            Command::RemoveImportProfile { id } => {
                remove(&mut model!().import_profiles, "source", &id, |p| p.id == id)?;
            }
            Command::PutVersion { version } => {
                put(&mut self.versions, version, None, |a, b| a.id == b.id);
            }
            Command::RemoveVersion { id } => {
                remove(&mut self.versions, "version", &id, |v| v.id == id)?;
            }
            Command::SetRate {
                version,
                period,
                currency,
                rate,
            } => {
                self.open(&version, period)?;
                let key = RateKey {
                    version,
                    period,
                    currency,
                };
                match rate {
                    Some(rate) => {
                        self.rates.insert(key, rate);
                    }
                    None => {
                        self.rates.remove(&key);
                    }
                }
            }
            Command::SetMetricValues {
                metric,
                version,
                period,
                values,
                replace,
            } => {
                self.open(&version, period)?;
                let key = MetricKey {
                    metric,
                    version,
                    period,
                };
                let table = self.metrics.entry(key.clone()).or_default();
                let table = Arc::make_mut(table);
                if replace {
                    table.clear();
                }
                for v in values {
                    let at = (v.object, v.to);
                    match v.value {
                        Some(value) => {
                            table.insert(at, value);
                        }
                        None => {
                            table.remove(&at);
                        }
                    }
                }
                if table.is_empty() {
                    self.metrics.remove(&key);
                }
            }
            Command::AddBatch { batch } => {
                self.open(&batch.version, batch.period)?;
                batch.check_currencies()?;
                self.batches.push(batch);
            }
            Command::RemoveBatch { id } => {
                let batch = self
                    .batches
                    .iter()
                    .find(|b| b.id == id)
                    .ok_or_else(|| Error::NotFound(format!("import \"{id}\"")))?;
                self.open(&batch.version, batch.period)?;
                self.batches.retain(|b| b.id != id);
            }
            Command::ClosePeriod { version, period } => {
                self.open(&version, period)?;
                let closing = Closing {
                    model: self.model.clone(),
                    author: author.to_string(),
                    at: at.to_string(),
                };
                self.closings.insert((version, period), closing);
            }
            Command::ReopenPeriod { version, period } => {
                if self.closings.remove(&(version.clone(), period)).is_none() {
                    return Err(Error::invalid(format!("{version} {period} is not closed")));
                }
            }
            Command::PutScenario { scenario } => {
                put(&mut self.scenarios, scenario, None, |a, b| a.id == b.id);
            }
            Command::RemoveScenario { id } => {
                remove(&mut self.scenarios, "scenario", &id, |s| s.id == id)?;
            }
            Command::PutReport { report, position } => {
                put(&mut self.reports, report, position, |a, b| a.id == b.id);
            }
            Command::RemoveReport { id } => {
                remove(&mut self.reports, "report", &id, |r| r.id == id)?;
            }
        }
        Ok(())
    }
}
