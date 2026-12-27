//! What a cost model is made of. Every type here is plain data that goes into the client's file.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{Decimal, Period};

/// A stable identifier chosen by the user, such as `APP-CRM`. Names may change, ids do not.
pub type Id = String;

/// How text is compared wherever a value is matched: trimmed, ignoring case.
pub fn fold(text: &str) -> String {
    text.trim().to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub settings: Settings,
    pub tiers: Vec<Tier>,
    pub dimensions: Vec<Dimension>,
    pub metrics: Vec<Metric>,
    pub objects: BTreeMap<Id, CostObject>,
    pub assignment_rules: Vec<AssignmentRule>,
    pub allocation_rules: Vec<AllocationRule>,
    pub taxonomies: Vec<Taxonomy>,
    pub import_profiles: Vec<ImportProfile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub name: String,
    /// The reporting currency, as an ISO 4217 code.
    pub currency: String,
    /// Decimals of delivered figures.
    pub decimals: u8,
    /// First month of the fiscal year, 1 to 12.
    pub fiscal_year_start: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub unit: String,
    /// True when a value is about a pair of cost objects: hours of a team (source) on a project.
    #[serde(default)]
    pub pair: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostObject {
    pub id: Id,
    pub name: String,
    pub tier: Id,
    /// Another object of the same tier that groups this one. A parent never holds cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
    #[serde(default)]
    pub pass_through: bool,
    /// Other spellings by which ledger values refer to this object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dimensions: BTreeMap<Id, String>,
    /// Taxonomy id to category id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<Id, Id>,
}

/// All clauses must hold. An empty condition matches everything.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Condition(pub Vec<Clause>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clause {
    pub dimension: Id,
    pub test: Test,
}

/// Text is compared with [`fold`]. Every test but `empty` and `not_in` fails on an empty value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Test {
    In(Vec<String>),
    NotIn(Vec<String>),
    Contains(String),
    StartsWith(String),
    Empty,
    NotEmpty,
}

impl Test {
    pub fn holds(&self, value: &str) -> bool {
        let value = fold(value);
        match self {
            Test::In(list) => !value.is_empty() && list.iter().any(|v| fold(v) == value),
            Test::NotIn(list) => !list.iter().any(|v| fold(v) == value),
            Test::Contains(part) => !value.is_empty() && value.contains(&fold(part)),
            Test::StartsWith(part) => !value.is_empty() && value.starts_with(&fold(part)),
            Test::Empty => value.is_empty(),
            Test::NotEmpty => !value.is_empty(),
        }
    }
}

impl Condition {
    pub fn holds<'a>(&self, value: impl Fn(&str) -> &'a str) -> bool {
        self.0.iter().all(|c| c.test.holds(value(&c.dimension)))
    }
}

/// Places whole ledger lines. The first rule that matches a line decides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssignmentRule {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub when: Condition,
    pub to: Placement,
    #[serde(default)]
    pub valid: Validity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Object(Id),
    /// The first-tier object that the line's value for this dimension names.
    Follow(Id),
    /// Left out of the tiers by choice, and shown as such.
    Exclude,
}

/// The periods a rule applies to, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Validity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Period>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Period>,
}

impl Validity {
    pub fn covers(self, period: Period) -> bool {
        self.from.is_none_or(|p| p <= period) && self.to.is_none_or(|p| period <= p)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationRule {
    pub id: Id,
    pub name: String,
    /// The tier the sources belong to.
    pub tier: Id,
    pub sources: Selection,
    #[serde(default)]
    pub reach: Reach,
    pub method: Method,
    #[serde(default)]
    pub valid: Validity,
}

/// Pass-through objects are selected only when a list names them. Parents never are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    All,
    List(Vec<Id>),
    /// By the dimensions of the cost objects.
    Where(Condition),
    /// Every object below this parent, at any depth.
    Under(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    #[default]
    NextTier,
    Peers,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// In proportion to a metric of the targets, or of the pair source and target.
    Driver {
        metric: Id,
        targets: Selection,
        /// Keeps each part among the targets that share its value: the source object's own value
        /// for this dimension or, if it has none, the one its cost carries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        matching: Option<Id>,
    },
    /// Percentages of what the earlier rules left.
    Shares(Vec<Portion>),
    /// Fixed amounts in the reporting currency.
    Amounts(Vec<Portion>),
    /// To the next-tier object named by a dimension the cost carries. Cost without a value goes
    /// on to the next rule.
    Follow { dimension: Id },
    /// Keeps a percentage unallocated on purpose.
    Hold { percent: Decimal },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Portion {
    pub object: Id,
    pub value: Decimal,
}

/// A classification of cost objects. It neither holds nor moves cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taxonomy {
    pub id: Id,
    pub name: String,
    pub version: String,
    pub categories: Vec<Category>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: Id,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
}

/// How the files of one source are read, saved so that next month needs no questions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportProfile {
    /// The source, such as `general-ledger`.
    pub id: Id,
    pub format: TextFormat,
    pub content: ImportContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextFormat {
    #[serde(default)]
    pub encoding: Encoding,
    /// Between columns, for text files.
    pub delimiter: char,
    pub decimal_mark: DecimalMark,
    pub dates: DateOrder,
    /// Rows above the header.
    #[serde(default)]
    pub skip_rows: usize,
    /// The sheet to read from a workbook; the first one when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
}

impl Default for TextFormat {
    fn default() -> Self {
        Self {
            encoding: Encoding::Utf8,
            delimiter: ',',
            decimal_mark: DecimalMark::Point,
            dates: DateOrder::YearFirst,
            skip_rows: 0,
            sheet: None,
        }
    }
}

/// How the bytes of a text file become characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    #[default]
    Utf8,
    /// What Windows spreadsheets write as "CSV" in Western Europe.
    Windows1252,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecimalMark {
    /// `1,234.50`
    Point,
    /// `1.234,50`
    Comma,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateOrder {
    /// `2026-03-31`, `2026-03`, `202603`
    YearFirst,
    /// `31/03/2026`
    DayFirst,
    /// `03/31/2026`
    MonthFirst,
}

/// A value that comes from a column, or is the same for the whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Column(String),
    Fixed(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportContent {
    Ledger {
        amount: AmountColumns,
        currency: Input,
        /// A column of dates or periods, or one period for the file.
        period: Input,
        /// Dimension id to column name.
        dimensions: BTreeMap<Id, String>,
    },
    Metrics {
        metric: Input,
        period: Input,
        object: String,
        /// The column of the second object, for metrics about pairs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmountColumns {
    Signed(String),
    DebitCredit { debit: String, credit: String },
}

impl Model {
    pub fn tier_index(&self, id: &str) -> Option<usize> {
        self.tiers.iter().position(|t| t.id == id)
    }

    /// Objects that group others and so hold no cost.
    pub fn parents(&self) -> BTreeSet<&str> {
        self.objects
            .values()
            .filter_map(|o| o.parent.as_deref())
            .collect()
    }

    /// The cost objects of `tier` that a selection picks, in id order.
    pub fn select<'a>(&'a self, tier: &str, selection: &Selection) -> Vec<&'a CostObject> {
        let parents = self.parents();
        let leaves = self
            .objects
            .values()
            .filter(|o| o.tier == tier && !parents.contains(o.id.as_str()));
        match selection {
            Selection::List(ids) => leaves.filter(|o| ids.contains(&o.id)).collect(),
            Selection::All => leaves.filter(|o| !o.pass_through).collect(),
            Selection::Where(condition) => leaves
                .filter(|o| !o.pass_through)
                .filter(|o| condition.holds(|d| o.dimensions.get(d).map_or("", String::as_str)))
                .collect(),
            Selection::Under(parent) => leaves
                .filter(|o| !o.pass_through && self.is_under(o, parent))
                .collect(),
        }
    }

    fn is_under(&self, object: &CostObject, ancestor: &str) -> bool {
        let mut at = object.parent.as_deref();
        // Bounded so that a loop of parents, which validation reports, cannot hang.
        for _ in 0..=MAX_DEPTH {
            match at {
                Some(id) if id == ancestor => return true,
                Some(id) => at = self.objects.get(id).and_then(|o| o.parent.as_deref()),
                None => return false,
            }
        }
        false
    }

    /// Everything that can name a leaf object of a tier in a ledger value, folded.
    pub(crate) fn names_in_tier(&self, tier: &str) -> BTreeMap<String, &CostObject> {
        let parents = self.parents();
        self.objects
            .values()
            .filter(|o| o.tier == tier && !parents.contains(o.id.as_str()))
            .flat_map(|o| o.names().map(move |n| (fold(n), o)))
            .collect()
    }

    /// The model without what belongs to one client, and the list of what was left out.
    ///
    /// Cost objects stay only with `keep_objects`. Without them, rules that name objects are
    /// dropped, because they would refer to nothing.
    pub fn template(&self, keep_objects: bool) -> (Model, Vec<String>) {
        let mut model = self.clone();
        let mut dropped = Vec::new();
        if keep_objects {
            return (model, dropped);
        }
        model.settings.name = "Untitled".into();
        if !model.objects.is_empty() {
            dropped.push(format!("{} cost objects", model.objects.len()));
        }
        model.objects.clear();
        // A sheet, a column or a source can be named after the client.
        dropped.extend(
            std::mem::take(&mut model.import_profiles)
                .iter()
                .map(|p| format!("how to read source \"{}\"", p.id)),
        );
        model.assignment_rules.retain(|rule| {
            let keep = !matches!(rule.to, Placement::Object(_));
            if !keep {
                dropped.push(format!("assignment rule \"{}\"", rule.name));
            }
            keep
        });
        let names_object = |s: &Selection| matches!(s, Selection::List(_) | Selection::Under(_));
        model.allocation_rules.retain(|rule| {
            let keep = !names_object(&rule.sources)
                && match &rule.method {
                    Method::Driver { targets, .. } => !names_object(targets),
                    Method::Shares(_) | Method::Amounts(_) => false,
                    Method::Follow { .. } | Method::Hold { .. } => true,
                };
            if !keep {
                dropped.push(format!("allocation rule \"{}\"", rule.name));
            }
            keep
        });
        (model, dropped)
    }

    /// Values written into rules, for a person to check before a template leaves a client.
    pub fn rule_values(&self) -> BTreeSet<String> {
        let mut conditions: Vec<&Condition> =
            self.assignment_rules.iter().map(|r| &r.when).collect();
        for rule in &self.allocation_rules {
            let targets = match &rule.method {
                Method::Driver { targets, .. } => Some(targets),
                _ => None,
            };
            for selection in [Some(&rule.sources), targets].into_iter().flatten() {
                if let Selection::Where(condition) = selection {
                    conditions.push(condition);
                }
            }
        }
        conditions
            .into_iter()
            .flat_map(|c| &c.0)
            .flat_map(|c| match &c.test {
                Test::In(v) | Test::NotIn(v) => v.clone(),
                Test::Contains(v) | Test::StartsWith(v) => vec![v.clone()],
                Test::Empty | Test::NotEmpty => vec![],
            })
            .collect()
    }

    /// Every broken rule of the model, in words.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut say = |message: String| out.push(message);

        let s = &self.settings;
        if s.currency.len() != 3 || !s.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            say(format!(
                "currency \"{}\" is not a three-letter code",
                s.currency
            ));
        }
        if s.decimals > 6 {
            say("delivered figures have at most six decimals".into());
        }
        if !(1..=12).contains(&s.fiscal_year_start) {
            say("the fiscal year starts in a month from 1 to 12".into());
        }

        for (kind, ids) in [
            ("tier", self.tiers.iter().map(|t| &t.id).collect::<Vec<_>>()),
            ("dimension", self.dimensions.iter().map(|d| &d.id).collect()),
            ("metric", self.metrics.iter().map(|m| &m.id).collect()),
            (
                "cost object",
                self.objects.values().map(|o| &o.id).collect(),
            ),
            (
                "assignment rule",
                self.assignment_rules.iter().map(|r| &r.id).collect(),
            ),
            (
                "allocation rule",
                self.allocation_rules.iter().map(|r| &r.id).collect(),
            ),
            ("taxonomy", self.taxonomies.iter().map(|t| &t.id).collect()),
            (
                "source",
                self.import_profiles.iter().map(|p| &p.id).collect(),
            ),
        ] {
            let mut seen = BTreeSet::new();
            for id in ids {
                if let Some(problem) = id_problem(id) {
                    say(format!("{kind} id \"{id}\" {problem}"));
                }
                if !seen.insert(fold(id)) {
                    say(format!("two {kind}s have the id \"{id}\""));
                }
            }
        }

        let too_deep = |start: Option<&str>, parent: &dyn Fn(&str) -> Option<Id>| {
            let mut at = start.map(Id::from);
            for _ in 0..MAX_DEPTH {
                match at {
                    Some(id) => at = parent(&id),
                    None => return false,
                }
            }
            at.is_some()
        };
        let has_dimension = |id: &str| self.dimensions.iter().any(|d| d.id == id);
        for taxonomy in &self.taxonomies {
            let ids: BTreeSet<&str> = taxonomy.categories.iter().map(|c| c.id.as_str()).collect();
            let above: BTreeMap<&str, Option<Id>> = taxonomy
                .categories
                .iter()
                .map(|c| (c.id.as_str(), c.parent.clone()))
                .collect();
            if ids.len() != taxonomy.categories.len() {
                say(format!(
                    "taxonomy \"{}\" repeats a category id",
                    taxonomy.name
                ));
            }
            for category in &taxonomy.categories {
                if category
                    .parent
                    .as_deref()
                    .is_some_and(|p| !ids.contains(p) || p == category.id)
                {
                    say(format!(
                        "category \"{}\" has an unknown parent",
                        category.name
                    ));
                } else if too_deep(category.parent.as_deref(), &|id| {
                    above.get(id).cloned().flatten()
                }) {
                    say(format!(
                        "category \"{}\" sits under itself, or more than {MAX_DEPTH} levels down",
                        category.name
                    ));
                }
            }
        }

        let parents = self.parents();
        for (key, o) in &self.objects {
            let who = format!("cost object \"{}\"", o.name);
            if *key != o.id {
                say(format!("{who} is filed under another id"));
            }
            if self.tier_index(&o.tier).is_none() {
                say(format!("{who} is in unknown tier \"{}\"", o.tier));
            }
            if let Some(parent) = &o.parent {
                match self.objects.get(parent) {
                    None => say(format!("{who} has unknown parent \"{parent}\"")),
                    Some(p) if p.tier != o.tier => {
                        say(format!("{who} and its parent are in different tiers"));
                    }
                    Some(p) if p.pass_through => {
                        say(format!("{who} cannot sit under a pass-through object"));
                    }
                    Some(_) if self.is_under(o, &o.id) => {
                        say(format!("{who} is its own ancestor"));
                    }
                    Some(_)
                        if too_deep(Some(parent), &|id| {
                            self.objects.get(id).and_then(|o| o.parent.clone())
                        }) =>
                    {
                        say(format!("{who} is more than {MAX_DEPTH} levels down"));
                    }
                    Some(_) => {}
                }
            }
            for dimension in o.dimensions.keys().filter(|d| !has_dimension(d)) {
                say(format!("{who} uses unknown dimension \"{dimension}\""));
            }
            for (taxonomy, category) in &o.categories {
                let known = self
                    .taxonomies
                    .iter()
                    .find(|t| t.id == *taxonomy)
                    .is_some_and(|t| t.categories.iter().any(|c| c.id == *category));
                if !known {
                    say(format!(
                        "{who} has unknown category \"{category}\" of \"{taxonomy}\""
                    ));
                }
            }
        }
        for tier in &self.tiers {
            let mut owners: BTreeMap<String, &str> = BTreeMap::new();
            for o in self.objects.values().filter(|o| o.tier == tier.id) {
                for name in o.names() {
                    if fold(name).is_empty() {
                        say(format!("cost object \"{}\" has an empty name", o.id));
                    } else if owners
                        .insert(fold(name), &o.id)
                        .is_some_and(|other| other != o.id)
                    {
                        say(format!(
                            "\"{name}\" names two cost objects of tier \"{}\"",
                            tier.name
                        ));
                    }
                }
            }
        }

        let object_problem = |id: &str, tier: &str| match self.objects.get(id) {
            None => Some(format!("refers to unknown cost object \"{id}\"")),
            Some(o) if o.tier != tier => Some(format!(
                "refers to \"{}\", which is not in tier \"{tier}\"",
                o.name
            )),
            Some(o) if parents.contains(o.id.as_str()) => Some(format!(
                "refers to \"{}\", a parent that cannot hold cost",
                o.name
            )),
            Some(_) => None,
        };
        let condition_problem = |c: &Condition| {
            c.0.iter()
                .find(|c| !has_dimension(&c.dimension))
                .map(|c| format!("uses unknown dimension \"{}\"", c.dimension))
        };
        let selection_problems = |s: &Selection, tier: &str| -> Vec<String> {
            match s {
                Selection::All => vec![],
                Selection::Where(c) => condition_problem(c).into_iter().collect(),
                Selection::List(ids) => ids
                    .iter()
                    .filter_map(|id| object_problem(id, tier))
                    .collect(),
                Selection::Under(id) => match self.objects.get(id) {
                    Some(o) if o.tier == tier => vec![],
                    _ => vec![format!(
                        "groups by \"{id}\", which is not in tier \"{tier}\""
                    )],
                },
            }
        };
        let validity_problem = |v: Validity| {
            matches!((v.from, v.to), (Some(a), Some(b)) if a > b)
                .then(|| "ends before it starts".to_string())
        };

        for rule in &self.assignment_rules {
            let mut found: Vec<String> = condition_problem(&rule.when).into_iter().collect();
            found.extend(validity_problem(rule.valid));
            match &rule.to {
                Placement::Object(id) => match self.tiers.first() {
                    Some(first) => found.extend(object_problem(id, &first.id)),
                    None => found.push("needs a first tier".into()),
                },
                Placement::Follow(d) if !has_dimension(d) => {
                    found.push(format!("follows unknown dimension \"{d}\""));
                }
                Placement::Follow(_) | Placement::Exclude => {}
            }
            for problem in found {
                say(format!("assignment rule \"{}\" {problem}", rule.name));
            }
        }

        for rule in &self.allocation_rules {
            let mut found: Vec<String> = validity_problem(rule.valid).into_iter().collect();
            match self.tier_index(&rule.tier) {
                None => found.push(format!("starts from unknown tier \"{}\"", rule.tier)),
                Some(at) => {
                    found.extend(selection_problems(&rule.sources, &rule.tier));
                    let target = match rule.reach {
                        Reach::Peers => Some(&self.tiers[at]),
                        Reach::NextTier => self.tiers.get(at + 1),
                    };
                    match target {
                        Some(t) => found.extend(self.method_problems(
                            rule,
                            &t.id,
                            &object_problem,
                            &selection_problems,
                        )),
                        None => found.push("starts from the last tier, which has no next".into()),
                    }
                }
            }
            for problem in found {
                say(format!("allocation rule \"{}\" {problem}", rule.name));
            }
        }

        for profile in &self.import_profiles {
            if let ImportContent::Ledger { dimensions, .. } = &profile.content {
                for d in dimensions.keys().filter(|d| !has_dimension(d)) {
                    say(format!(
                        "source \"{}\" fills unknown dimension \"{d}\"",
                        profile.id
                    ));
                }
            }
        }
        out
    }

    fn method_problems(
        &self,
        rule: &AllocationRule,
        target: &str,
        object_problem: &dyn Fn(&str, &str) -> Option<String>,
        selection_problems: &dyn Fn(&Selection, &str) -> Vec<String>,
    ) -> Vec<String> {
        let mut found = Vec::new();
        let unknown_dimension = |d: &Id| !self.dimensions.iter().any(|x| x.id == *d);
        match &rule.method {
            Method::Driver {
                metric,
                targets,
                matching,
            } => {
                if !self.metrics.iter().any(|m| m.id == *metric) {
                    found.push(format!("uses unknown metric \"{metric}\""));
                }
                if let Some(d) = matching.as_ref().filter(|d| unknown_dimension(d)) {
                    found.push(format!("matches on unknown dimension \"{d}\""));
                }
                found.extend(selection_problems(targets, target));
            }
            Method::Shares(portions) | Method::Amounts(portions) => {
                let mut seen = BTreeSet::new();
                for portion in portions {
                    found.extend(object_problem(&portion.object, target));
                    if portion.value.is_negative() {
                        found.push(format!("gives \"{}\" a negative value", portion.object));
                    }
                    if !seen.insert(&portion.object) {
                        found.push(format!("names \"{}\" twice", portion.object));
                    }
                }
                if portions.is_empty() {
                    found.push("has no targets".into());
                }
            }
            Method::Follow { dimension } => {
                if unknown_dimension(dimension) {
                    found.push(format!("follows unknown dimension \"{dimension}\""));
                }
                if rule.reach == Reach::Peers {
                    found
                        .push("follows a dimension to peers; only the next tier is allowed".into());
                }
            }
            Method::Hold { percent } => {
                if percent.is_negative() || *percent > Decimal::HUNDRED {
                    found.push("holds back a percentage outside 0 to 100".into());
                }
                if rule.reach == Reach::Peers {
                    found.push("holds cost back, so it cannot reach peers".into());
                }
            }
        }
        found
    }
}

impl CostObject {
    /// Id, name and aliases.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        [self.id.as_str(), self.name.as_str()]
            .into_iter()
            .chain(self.aliases.iter().map(String::as_str))
    }
}

/// Deep enough for any organisation, and shallow enough to walk by recursion.
pub(crate) const MAX_DEPTH: usize = 32;

pub(crate) fn id_problem(id: &str) -> Option<&'static str> {
    if id.is_empty() || id.len() > 120 {
        Some("must have 1 to 120 bytes")
    } else if id.trim() != id || id.chars().any(char::is_control) {
        Some("has blanks at the ends or control characters")
    } else {
        None
    }
}
