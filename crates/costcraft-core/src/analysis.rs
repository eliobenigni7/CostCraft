//! Breaks the cost of a tier down by any combination of axes (ADR 0012).
//!
//! What a cell holds is a mix of ledger lines, and whatever leaves the cell takes the same mix
//! with it. So the mix is carried forward from the ledger to the tier, one label for each
//! combination of values that the axes and filters tell apart. Each move draws from what the cell
//! still holds, which keeps both the cost of every object and the total of every value exact.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::engine::{Place, Reason, Run};
use crate::trace::LineShare;
use crate::{Column, CostObject, Decimal, Error, Id, Model, Period, apportion, fold};

/// Parts a breakdown may be split into on its way. About 2 GB and a few seconds.
const MAX_PARTS: usize = 50_000_000;
/// Columns before the rest are added together.
const MAX_COLUMNS: usize = 200;
/// Nested levels of rows.
pub const MAX_ROW_AXES: usize = 3;

/// What rows, columns and filters tell apart. Written as text, such as `dimension:vendor`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Axis {
    /// The cost objects of the tier.
    Object,
    /// The topmost parent of each object.
    Group,
    /// The category of each object in a taxonomy.
    Category(Id),
    /// The topmost parent of that category.
    TopCategory(Id),
    /// A dimension of the cost objects themselves.
    Attribute(Id),
    /// A dimension of the ledger lines the cost came from.
    Dimension(Id),
    /// The object of an earlier tier the cost came through.
    Through(Id),
    /// Why cost stopped before the tier.
    Reason,
    Period,
    Quarter,
    Year,
}

impl Axis {
    pub fn is_time(&self) -> bool {
        matches!(self, Axis::Period | Axis::Quarter | Axis::Year)
    }

    /// True when it shows values of ledger lines rather than of the model.
    pub fn reads_lines(&self) -> bool {
        matches!(self, Axis::Dimension(_))
    }

    /// True when its members are written by people, so that upper and lower case are one.
    fn folds(&self) -> bool {
        matches!(self, Axis::Dimension(_) | Axis::Attribute(_))
    }

    /// Its name for people. Ids unknown to the model are shown as they are.
    pub fn name(&self, model: &Model, tier: &str) -> String {
        let tier_name = |id: &str| {
            let tier = model.tiers.iter().find(|t| t.id == id);
            tier.map_or(id.to_string(), |t| t.name.clone())
        };
        let taxonomy = |id: &str| {
            let found = model.taxonomies.iter().find(|t| t.id == id);
            found.map_or(id.to_string(), |t| t.name.clone())
        };
        let dimension = |id: &str| {
            let found = model.dimensions.iter().find(|d| d.id == id);
            found.map_or(id.to_string(), |d| d.name.clone())
        };
        match self {
            Axis::Object => tier_name(tier),
            Axis::Group => format!("{} groups", tier_name(tier)),
            Axis::Category(id) => taxonomy(id),
            Axis::TopCategory(id) => format!("{}, top level", taxonomy(id)),
            Axis::Attribute(id) => format!("{} of {}", dimension(id), tier_name(tier)),
            Axis::Dimension(id) => dimension(id),
            Axis::Through(id) => tier_name(id),
            Axis::Reason => "Reason unallocated".into(),
            Axis::Period => "Month".into(),
            Axis::Quarter => "Fiscal quarter".into(),
            Axis::Year => "Fiscal year".into(),
        }
    }

    /// Every axis that a breakdown of `tier` can use.
    pub fn all(model: &Model, tier: &str) -> Vec<Axis> {
        let mut out = vec![Axis::Object];
        if model
            .objects
            .values()
            .any(|o| o.tier == tier && o.parent.is_some())
        {
            out.push(Axis::Group);
        }
        out.extend(
            model
                .tiers
                .iter()
                .take_while(|t| t.id != tier)
                .map(|t| Axis::Through(t.id.clone())),
        );
        out.extend(
            model
                .dimensions
                .iter()
                .map(|d| Axis::Dimension(d.id.clone())),
        );
        for taxonomy in &model.taxonomies {
            if model
                .objects
                .values()
                .any(|o| o.tier == tier && o.categories.contains_key(&taxonomy.id))
            {
                out.push(Axis::TopCategory(taxonomy.id.clone()));
                out.push(Axis::Category(taxonomy.id.clone()));
            }
        }
        out.extend(
            model
                .dimensions
                .iter()
                .filter(|d| {
                    model
                        .objects
                        .values()
                        .any(|o| o.tier == tier && o.dimensions.contains_key(&d.id))
                })
                .map(|d| Axis::Attribute(d.id.clone())),
        );
        out.extend([Axis::Period, Axis::Quarter, Axis::Year, Axis::Reason]);
        out
    }
}

impl fmt::Display for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Axis::Object => write!(f, "object"),
            Axis::Group => write!(f, "group"),
            Axis::Category(id) => write!(f, "category:{id}"),
            Axis::TopCategory(id) => write!(f, "top-category:{id}"),
            Axis::Attribute(id) => write!(f, "attribute:{id}"),
            Axis::Dimension(id) => write!(f, "dimension:{id}"),
            Axis::Through(id) => write!(f, "through:{id}"),
            Axis::Reason => write!(f, "reason"),
            Axis::Period => write!(f, "period"),
            Axis::Quarter => write!(f, "quarter"),
            Axis::Year => write!(f, "year"),
        }
    }
}

impl FromStr for Axis {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let axis = match text.trim().split_once(':') {
            None => match text.trim() {
                "object" => Some(Axis::Object),
                "group" => Some(Axis::Group),
                "reason" => Some(Axis::Reason),
                "period" => Some(Axis::Period),
                "quarter" => Some(Axis::Quarter),
                "year" => Some(Axis::Year),
                _ => None,
            },
            Some((_, "")) => None,
            Some((kind, id)) => match kind {
                "category" => Some(Axis::Category(id.into())),
                "top-category" => Some(Axis::TopCategory(id.into())),
                "attribute" => Some(Axis::Attribute(id.into())),
                "dimension" => Some(Axis::Dimension(id.into())),
                "through" => Some(Axis::Through(id.into())),
                _ => None,
            },
        };
        axis.ok_or_else(|| {
            format!(
                "\"{text}\" is not an axis; use object, group, period, quarter, year, reason, \
                 dimension:ID, through:TIER, category:TAXONOMY, top-category:TAXONOMY or \
                 attribute:ID"
            )
        })
    }
}

impl TryFrom<String> for Axis {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Axis> for String {
    fn from(axis: Axis) -> String {
        axis.to_string()
    }
}

/// One member of an axis. Values of dimensions are folded, objects and categories are ids.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Value(String),
    /// The members beyond the largest ones, added together.
    Others,
    /// Without a value on this axis.
    None,
    /// Stopped before the tier.
    Unallocated,
    /// In a period whose model had no such tier.
    WithoutTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub key: Key,
    pub name: String,
}

/// Keeps the listed members of an axis, or all but them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub axis: Axis,
    pub keys: Vec<Key>,
    #[serde(default)]
    pub except: bool,
}

impl Filter {
    fn keeps(&self, key: &Key) -> bool {
        let same = |k: &Key| match (k, key) {
            // Written by hand, a value may be in any case.
            (Key::Value(a), Key::Value(b)) if self.axis.folds() => fold(a) == *b,
            _ => k == key,
        };
        self.keys.iter().any(same) != self.except
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Include {
    /// The whole ledger: what reached the tier and what did not.
    #[default]
    Everything,
    Allocated,
    Unallocated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    /// Largest first, whatever the sign.
    #[default]
    Value,
    /// Largest change first, in a comparison.
    Change,
    Name,
}

/// A question about the cost of a tier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    pub tier: Id,
    /// Outermost first.
    pub rows: Vec<Axis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Axis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub include: Include,
    /// How many members to tell apart at each level; the rest are added together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<u32>,
    #[serde(default)]
    pub sort: SortBy,
}

impl Analysis {
    pub fn new(tier: &str, rows: Vec<Axis>) -> Self {
        Self {
            tier: tier.into(),
            rows,
            columns: None,
            filters: vec![],
            include: Include::default(),
            top: None,
            sort: SortBy::default(),
        }
    }

    pub fn axes(&self) -> impl Iterator<Item = &Axis> {
        self.rows
            .iter()
            .chain(&self.columns)
            .chain(self.filters.iter().map(|f| &f.axis))
    }

    /// What is wrong whatever the model is.
    pub(crate) fn shape_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.rows.is_empty() || self.rows.len() > MAX_ROW_AXES {
            out.push(format!(
                "a breakdown has 1 to {MAX_ROW_AXES} levels of rows"
            ));
        }
        let mut seen = BTreeSet::new();
        for axis in self.rows.iter().chain(&self.columns) {
            if !seen.insert(axis) {
                out.push(format!("a breakdown uses \"{axis}\" twice"));
            }
        }
        if self.filters.iter().any(|f| f.keys.is_empty()) {
            out.push("a filter names at least one member".into());
        }
        if self.top == Some(0) {
            out.push("a breakdown shows at least one member".into());
        }
        out
    }

    /// Why it cannot be answered with this model, such as after a tier was removed.
    pub fn problems(&self, model: &Model) -> Vec<String> {
        let mut out = self.shape_problems();
        let Some(tier) = model.tier_index(&self.tier) else {
            out.push(format!("tier \"{}\" does not exist", self.tier));
            return out;
        };
        for axis in self.axes().collect::<BTreeSet<_>>() {
            let known = match axis {
                Axis::Category(id) | Axis::TopCategory(id) => {
                    model.taxonomies.iter().any(|t| t.id == *id)
                }
                Axis::Attribute(id) | Axis::Dimension(id) => {
                    model.dimensions.iter().any(|d| d.id == *id)
                }
                Axis::Through(id) => {
                    let at = model.tier_index(id);
                    if at.is_some_and(|at| at >= tier) {
                        out.push(format!("tier \"{id}\" is not before \"{}\"", self.tier));
                    }
                    at.is_some()
                }
                _ => true,
            };
            if !known {
                let text = axis.to_string();
                let (kind, id) = text.split_once(':').unwrap_or(("", &text));
                let kind = match axis {
                    Axis::Category(_) | Axis::TopCategory(_) => "taxonomy",
                    Axis::Through(_) => "tier",
                    Axis::Attribute(_) => "dimension",
                    _ => kind,
                };
                out.push(format!("{kind} \"{id}\" does not exist"));
            }
        }
        out
    }
}

/// The periods and version of one side of a comparison, or of the only one.
#[derive(Debug, Clone, Copy)]
pub struct Series<'a> {
    pub name: &'a str,
    pub runs: &'a [&'a Run],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PivotRow {
    pub depth: usize,
    #[serde(flatten)]
    pub member: Member,
    /// The members of the levels above, outermost first.
    pub above: Vec<Key>,
    /// The sum of the rows below it.
    pub is_parent: bool,
    pub cells: Vec<Decimal>,
}

impl PivotRow {
    pub fn total(&self) -> Decimal {
        self.cells.iter().copied().sum()
    }

    /// The last series less the one before it.
    pub fn change(&self) -> Decimal {
        change(&self.cells)
    }
}

fn change(cells: &[Decimal]) -> Decimal {
    match cells {
        [.., a, b] => *b - *a,
        _ => Decimal::ZERO,
    }
}

/// The answer. Rows at depth 0 add up to `totals`, and rows below a parent to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pivot {
    pub columns: Vec<Member>,
    pub rows: Vec<PivotRow>,
    pub totals: Vec<Decimal>,
    /// The columns are two series to compare, so they have a change and not a total.
    pub compares: bool,
}

impl Pivot {
    pub fn total(&self) -> Decimal {
        self.totals.iter().copied().sum()
    }

    pub fn change(&self) -> Decimal {
        change(&self.totals)
    }

    /// The same table rounded so that every column adds up at every level, and the columns to
    /// the total. The total of a row is the sum of what the row shows.
    pub fn deliver(&self, decimals: u8) -> Pivot {
        let mut out = self.clone();
        if self.compares {
            // Two answers to one question: each is rounded on its own.
            out.totals = self.totals.iter().map(|t| t.round(decimals)).collect();
        } else {
            out.totals = crate::deliver(&self.totals, decimals).1;
        }
        let mut owed = vec![Decimal::ZERO; out.rows.len()];
        for (column, total) in out.totals.iter().enumerate() {
            if self.compares {
                owed.fill(Decimal::ZERO);
            }
            deliver_rows(&mut out.rows, &mut owed, column, *total, decimals);
        }
        out
    }
}

/// Rounds the outermost of `rows` to add up to `total`, then the rows below each of them to it. So
/// a figure stays the same whatever is shown below it.
///
/// `owed` is what rounding took from each row in the columns before: who is owed most is rounded
/// up first, so that the totals of rows do not drift.
fn deliver_rows(
    rows: &mut [PivotRow],
    owed: &mut [Decimal],
    column: usize,
    total: Decimal,
    decimals: u8,
) {
    let Some(depth) = rows.first().map(|r| r.depth) else {
        return;
    };
    let level: Vec<usize> = (0..rows.len())
        .filter(|i| rows[*i].depth == depth)
        .collect();
    let exact: Vec<Decimal> = level.iter().map(|i| rows[*i].cells[column]).collect();
    let before: Vec<Decimal> = level.iter().map(|i| owed[*i]).collect();
    let shown = crate::decimal::deliver_to(total, &exact, &before, decimals);
    for (n, (at, shown)) in level.iter().zip(shown).enumerate() {
        let end = level.get(n + 1).copied().unwrap_or(rows.len());
        owed[*at] += exact[n] - shown;
        rows[*at].cells[column] = shown;
        deliver_rows(
            &mut rows[at + 1..end],
            &mut owed[at + 1..end],
            column,
            shown,
            decimals,
        );
    }
}

/// Answers a question about one series, or puts two side by side.
///
/// Objects are grouped as in the newest model of the last series, as in [`crate::tier_table`].
pub fn pivot(series: &[Series], analysis: &Analysis) -> Result<Pivot, Error> {
    let problems = analysis.shape_problems();
    if !problems.is_empty() {
        return Err(Error::Invalid(problems));
    }
    let compares = series.len() > 1;
    if compares && analysis.columns.is_some() {
        return Err(Error::invalid(
            "a comparison has its two sides as columns, so it takes no other",
        ));
    }
    let runs: Vec<&Run> = series.iter().flat_map(|s| s.runs).copied().collect();
    let names = Names::new(&runs, analysis);
    let slots = Slots::new(&runs, analysis, false);

    let mut axes: Vec<&Axis> = analysis.rows.iter().collect();
    axes.extend(&analysis.columns);
    let mut members: Vec<Members> = axes.iter().map(|_| Members::default()).collect();
    let mut sums: HashMap<Box<[u32]>, Decimal> = HashMap::new();
    let mut facts = all_facts(&runs, analysis, &slots, &names)?.into_iter();
    let column = |side: usize, path: &mut Vec<u32>| {
        if compares {
            path.push(side as u32);
        }
    };
    for (side, series) in series.iter().enumerate() {
        for run in series.runs {
            // A month without cost is a figure too.
            if axes.iter().all(|a| a.is_time()) {
                let mut path: Vec<u32> = axes
                    .iter()
                    .zip(&mut members)
                    .map(|(a, m)| m.code(names.time(a, run)))
                    .collect();
                column(side, &mut path);
                sums.entry(path.into()).or_default();
            } else if let Some(at) = axes.iter().position(|a| a.is_time())
                && at == analysis.rows.len()
            {
                members[at].code(names.time(axes[at], run));
            }
            for (fact, amount) in facts.next().into_iter().flatten() {
                let mut path: Vec<u32> = axes
                    .iter()
                    .zip(&mut members)
                    .map(|(a, m)| m.code(names.key(a, run, &fact, &slots)))
                    .collect();
                column(side, &mut path);
                *sums.entry(path.into()).or_default() += amount;
            }
        }
    }

    // Columns first, since the order of rows may depend on them.
    let depth = analysis.rows.len();
    let cells_of = |path: &[u32]| path[depth..].first().copied().unwrap_or(0) as usize;
    let (columns, place): (Vec<Member>, Vec<usize>) = if compares {
        let column = |(i, s): (usize, &Series)| Member {
            key: Key::Value(i.to_string()),
            name: s.name.into(),
        };
        let columns: Vec<Member> = series.iter().enumerate().map(column).collect();
        let place = (0..columns.len()).collect();
        (columns, place)
    } else if let Some(axis) = &analysis.columns {
        let found = &members[depth].keys;
        let mut totals = vec![vec![Decimal::ZERO]; found.len()];
        for (path, amount) in &sums {
            totals[cells_of(path)][0] += *amount;
        }
        let limit = analysis.top.map_or(MAX_COLUMNS, |t| t as usize);
        let limit = if axis.is_time() { usize::MAX } else { limit };
        let sort = match analysis.sort {
            SortBy::Change => SortBy::Value,
            other => other,
        };
        let all: Vec<u32> = (0..found.len() as u32).collect();
        let order = names.arrange(
            axis,
            found,
            all,
            |m| totals[m as usize].clone(),
            sort,
            limit,
        );
        let mut place = vec![0; found.len()];
        let mut columns = Vec::new();
        for group in order {
            for m in &group.members {
                place[*m as usize] = columns.len();
            }
            columns.push(group.member);
        }
        (columns, place)
    } else {
        let member = Member {
            key: Key::Value(String::new()),
            name: "Cost".into(),
        };
        (vec![member], vec![0])
    };

    let mut leaves: BTreeMap<Box<[u32]>, Vec<Decimal>> = BTreeMap::new();
    for (path, amount) in &sums {
        let at = place.get(cells_of(path)).copied().unwrap_or(0);
        leaves
            .entry(path[..depth].into())
            .or_insert_with(|| vec![Decimal::ZERO; columns.len()])[at] += *amount;
    }
    let mut totals = vec![Decimal::ZERO; columns.len()];
    for cells in leaves.values() {
        add(&mut totals, cells);
    }
    let leaves: Vec<Leaf> = leaves
        .iter()
        .map(|(path, cells)| (&**path, cells.as_slice()))
        .collect();
    let mut rows = Vec::new();
    // Without another side there is no change to sort by.
    let sort = match analysis.sort {
        SortBy::Change if !compares => SortBy::Value,
        sort => sort,
    };
    let analysis = &Analysis {
        sort,
        ..analysis.clone()
    };
    names.rows(analysis, &members, &leaves, &mut Vec::new(), &mut rows);
    Ok(Pivot {
        columns,
        rows,
        totals,
        compares,
    })
}

/// What the filters of a breakdown keep, in words: `Vendor: all but Nimbus Cloud`.
pub fn filter_words(runs: &[&Run], analysis: &Analysis) -> Vec<String> {
    let names = Names::new(runs, analysis);
    let Some(model) = names.models.first() else {
        return vec![];
    };
    analysis
        .filters
        .iter()
        .map(|filter| {
            let list: Vec<String> = filter
                .keys
                .iter()
                .map(|k| match k {
                    // Written by hand, a value may be in any case.
                    Key::Value(v) if filter.axis.folds() => {
                        names.name(&filter.axis, &Key::Value(fold(v)))
                    }
                    k => names.name(&filter.axis, k),
                })
                .collect();
            let but = if filter.except { "all but " } else { "" };
            let axis = filter.axis.name(model, &analysis.tier);
            format!("{axis}: {but}{}", list.join(", "))
        })
        .collect()
}

/// The ledger lines behind one cell of a breakdown, with the position of the run of each.
///
/// `at` names the cell by the members of its row and column. The shares add up to the cell, but
/// for the last of the twelve decimals.
pub fn pivot_lines(
    runs: &[&Run],
    analysis: &Analysis,
    at: &[(Axis, Key)],
) -> Result<Vec<(usize, LineShare)>, Error> {
    if at.iter().any(|(_, key)| *key == Key::Others) {
        return Err(Error::invalid(
            "the rest is many members added together; show more of them first",
        ));
    }
    let mut analysis = analysis.clone();
    analysis.filters.extend(at.iter().map(|(axis, key)| Filter {
        axis: axis.clone(),
        keys: vec![key.clone()],
        except: false,
    }));
    let names = Names::new(runs, &analysis);
    let slots = Slots::new(runs, &analysis, true);
    let mut out = Vec::new();
    for (at, run) in runs.iter().enumerate() {
        // One at a time, since telling every cell apart takes far more parts than a table.
        let facts = facts(run, &analysis, &slots, &names, &AtomicUsize::new(0))?;
        // All lines of a cell move alike, so what is left of the cell says it for each of them.
        let mut left: BTreeMap<u32, Decimal> = BTreeMap::new();
        for (fact, amount) in facts {
            *left.entry(fact.codes[0]).or_default() += amount;
        }
        let mut lines: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for (b, batch) in run.batches.iter().enumerate() {
            let reader = slots.reader(batch.batch.lines.dimensions.iter());
            for (line, cell) in batch.cells.iter().enumerate() {
                if left.contains_key(cell) && reader.keeps(line) {
                    lines
                        .entry(*cell)
                        .or_default()
                        .push((b as u32, line as u32));
                }
            }
        }
        for (cell, lines) in lines {
            let sizes: Vec<Decimal> = lines
                .iter()
                .map(|(b, line)| run.batches[*b as usize].amount(*line as usize).abs())
                .collect();
            if left[&cell].is_zero() {
                continue;
            }
            let shares = apportion(left[&cell], &sizes).ok_or(Error::Overflow)?;
            out.extend(
                lines
                    .into_iter()
                    .zip(shares)
                    .filter(|(_, share)| !share.is_zero())
                    .map(|((batch, line), share)| (at, LineShare { batch, line, share })),
            );
        }
    }
    out.sort_by_key(|(at, l)| (std::cmp::Reverse(l.share.abs()), *at, l.batch, l.line));
    Ok(out)
}

fn add(to: &mut [Decimal], more: &[Decimal]) {
    for (to, more) in to.iter_mut().zip(more) {
        *to += *more;
    }
}

/// What a value is written on while cost moves: values of its line, and objects it came through.
struct Slots<'a> {
    slots: Vec<Slot<'a>>,
    /// The first code is the cell that the lines were placed in.
    origin: bool,
}

struct Slot<'a> {
    axis: &'a Axis,
    /// By code. Code 0 has no value.
    keys: Vec<Key>,
    names: Vec<String>,
    codes: HashMap<String, u32>,
    filters: Vec<&'a Filter>,
    /// By code, whether the filters keep it.
    keeps: Vec<bool>,
}

impl<'a> Slots<'a> {
    fn new(runs: &[&Run], analysis: &'a Analysis, origin: bool) -> Self {
        let mut slots: Vec<Slot> = Vec::new();
        for axis in analysis.axes() {
            // Lines are told apart by the cell they were placed in, so their values only filter.
            let carried = matches!(axis, Axis::Dimension(_) | Axis::Through(_));
            if !carried || slots.iter().any(|s| s.axis == axis) {
                continue;
            }
            // In the order of the values, so that the order of lines moves no figure.
            let mut found: BTreeMap<String, String> = BTreeMap::new();
            let mut see = |key: String, name: &str| {
                let known = found.entry(key).or_insert_with(|| name.to_string());
                if name < known.as_str() {
                    *known = name.to_string();
                }
            };
            for run in runs {
                match axis {
                    Axis::Dimension(id) => run
                        .batches
                        .iter()
                        .filter_map(|b| b.batch.lines.dimensions.get(id))
                        .flat_map(Column::values)
                        .filter(|v| !v.is_empty())
                        .for_each(|v| see(fold(v), v.trim())),
                    Axis::Through(tier) => run
                        .objects
                        .iter()
                        .filter(|o| run.model.tiers[o.tier].id == *tier)
                        .for_each(|o| see(o.id.clone(), &o.id)),
                    _ => {}
                }
            }
            let empty = match axis {
                Axis::Dimension(_) => Key::None,
                _ => Key::Unallocated,
            };
            let mut slot = Slot {
                axis,
                keys: vec![empty],
                names: vec![String::new()],
                codes: HashMap::new(),
                filters: analysis
                    .filters
                    .iter()
                    .filter(|f| f.axis == *axis)
                    .collect(),
                keeps: vec![],
            };
            for (key, name) in found {
                slot.codes.insert(key.clone(), slot.keys.len() as u32);
                slot.keys.push(Key::Value(key));
                slot.names.push(name);
            }
            slot.keeps = slot
                .keys
                .iter()
                .map(|k| slot.filters.iter().all(|f| f.keeps(k)))
                .collect();
            slots.push(slot);
        }
        Self { slots, origin }
    }

    fn width(&self) -> usize {
        self.slots.len() + usize::from(self.origin)
    }

    fn at(&self, axis: &Axis) -> Option<(usize, &Slot<'a>)> {
        let at = self.slots.iter().position(|s| s.axis == axis)?;
        Some((at + usize::from(self.origin), &self.slots[at]))
    }

    /// Reads the values of one import's lines as codes.
    fn reader<'b>(
        &'b self,
        columns: impl Iterator<Item = (&'b Id, &'b Column)> + Clone,
    ) -> Reader<'b> {
        let columns = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| {
                let Axis::Dimension(id) = slot.axis else {
                    return None;
                };
                let column = columns.clone().find(|(d, _)| *d == id).map(|(_, c)| c);
                let codes = column.map_or(vec![], |c| {
                    c.values()
                        .iter()
                        .map(|v| slot.codes.get(&fold(v)).copied().unwrap_or(0))
                        .collect()
                });
                Some((i + usize::from(self.origin), slot, column, codes))
            })
            .collect();
        Reader { columns }
    }
}

struct Reader<'b> {
    columns: Vec<(usize, &'b Slot<'b>, Option<&'b Column>, Vec<u32>)>,
}

impl Reader<'_> {
    fn code(column: Option<&Column>, codes: &[u32], line: usize) -> u32 {
        column.map_or(0, |c| codes[c.codes()[line] as usize])
    }

    fn keeps(&self, line: usize) -> bool {
        self.columns
            .iter()
            .all(|(_, slot, column, codes)| slot.keeps[Self::code(*column, codes, line) as usize])
    }
}

/// Combinations of codes, by number. Label 0 is everything the filters leave out: it stays in
/// the mix, since it takes its share of every move.
struct Labels {
    codes: Vec<Box<[u32]>>,
    index: HashMap<Box<[u32]>, u32>,
}

const OUT: u32 = 0;

impl Labels {
    fn new() -> Self {
        Self {
            codes: vec![Box::default()],
            index: HashMap::new(),
        }
    }

    fn of(&mut self, codes: &[u32]) -> u32 {
        if let Some(label) = self.index.get(codes) {
            return *label;
        }
        let label = self.codes.len() as u32;
        self.codes.push(codes.into());
        self.index.insert(codes.into(), label);
        label
    }
}

/// Where cost is when the question is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Stage {
    /// On this object of the tier.
    Reached(u32),
    Stopped(Reason),
    WithoutTier,
}

struct Fact {
    stage: Stage,
    codes: Box<[u32]>,
}

type Facts = Vec<(Fact, Decimal)>;

/// The facts of every run, in the order of the runs. Runs do not depend on each other, so they
/// are worked out side by side.
fn all_facts(
    runs: &[&Run],
    analysis: &Analysis,
    slots: &Slots,
    names: &Names,
) -> Result<Vec<Facts>, Error> {
    let parts = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(run) = runs.get(at) else {
                return done;
            };
            done.push((at, facts(run, analysis, slots, names, &parts)));
        }
    };
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut all = std::thread::scope(|scope| {
        let helpers: Vec<_> = (1..workers.min(runs.len()))
            .map(|_| scope.spawn(work))
            .collect();
        let mut all = work();
        for helper in helpers {
            all.extend(
                helper
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e)),
            );
        }
        all
    });
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, facts)| facts).collect()
}

/// The cost of one run by where it ended and by what it is written with, filters applied.
fn facts(
    run: &Run,
    analysis: &Analysis,
    slots: &Slots,
    names: &Names,
    parts: &AtomicUsize,
) -> Result<Facts, Error> {
    let mut labels = Labels::new();
    let mut held: Vec<Vec<(u32, Decimal)>> = vec![Vec::new(); run.cells.len()];
    let mut codes = vec![0u32; slots.width()];
    if !analysis.axes().any(Axis::reads_lines) {
        // Then lines need no telling apart, and each cell knows what they brought.
        for (cell, held) in held.iter_mut().enumerate() {
            if slots.origin {
                codes[0] = cell as u32;
            }
            held.push((labels.of(&codes), run.cells[cell].from_lines));
        }
    } else {
        let mut sums: HashMap<(u32, u32), Decimal> = HashMap::new();
        for batch in &run.batches {
            let reader = slots.reader(batch.batch.lines.dimensions.iter());
            for (line, cell) in batch.cells.iter().enumerate() {
                if slots.origin {
                    codes[0] = *cell;
                }
                let mut keep = true;
                for (at, slot, column, of) in &reader.columns {
                    let code = Reader::code(*column, of, line);
                    keep &= slot.keeps[code as usize];
                    // With the cell known, a value has done its work once the line passed.
                    codes[*at] = if slots.origin { 0 } else { code };
                }
                let label = if keep { labels.of(&codes) } else { OUT };
                *sums.entry((*cell, label)).or_default() += batch.amount(line);
            }
        }
        for ((cell, label), amount) in sums {
            held[cell as usize].push((label, amount));
        }
    }

    let mut ended: HashMap<(Stage, u32), Decimal> = HashMap::new();
    let mut end = |stage: Stage, label: u32, amount: Decimal| {
        if label != OUT && !amount.is_zero() {
            *ended.entry((stage, label)).or_default() += amount;
        }
    };
    let about_lines = analysis.include == Include::Everything
        && analysis.axes().all(|a| a.is_time() || a.reads_lines());
    if let Some(tier) = run.model.tier_index(&analysis.tier)
        && !about_lines
    {
        let mut start = vec![0u32; run.cells.len() + 1];
        for flow in &run.flows {
            start[flow.from as usize + 1] += 1;
        }
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut next = start.clone();
        let mut leaving = vec![0u32; run.flows.len()];
        for (i, flow) in run.flows.iter().enumerate() {
            let slot = &mut next[flow.from as usize];
            leaving[*slot as usize] = i as u32;
            *slot += 1;
        }
        let mut stopped: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, item) in run.unallocated.iter().enumerate() {
            stopped.entry(item.cell).or_default().push(i);
        }
        let place = |cell: u32| match run.cells[cell as usize].place {
            Place::Ledger => None,
            Place::Object(o) => Some(&run.objects[o as usize]),
        };
        let mut order: Vec<u32> = (0..run.cells.len() as u32)
            .filter(|c| place(*c).is_none_or(|o| o.tier <= tier))
            .collect();
        order.sort_by_key(|c| (place(*c).map(|o| o.rank), *c));

        for cell in order {
            let mut mix = std::mem::take(&mut held[cell as usize]);
            mix.sort_unstable_by_key(|(label, _)| *label);
            mix.dedup_by(|b, a| {
                let same = a.0 == b.0;
                if same {
                    a.1 += b.1;
                }
                same
            });
            let here = place(cell).map(|o| o.tier);
            // Cost that leaves an object for good is marked as having come through it.
            let through = here.and_then(|t| {
                let axis = Axis::Through(run.model.tiers[t].id.clone());
                let (at, slot) = slots.at(&axis)?;
                let code = *slot.codes.get(&place(cell)?.id)?;
                Some((at, code, slot.keeps[code as usize]))
            });
            let marked: Vec<u32> = match through {
                None => mix.iter().map(|(label, _)| *label).collect(),
                Some((_, _, false)) => vec![OUT; mix.len()],
                Some((at, code, true)) => mix
                    .iter()
                    .map(|(label, _)| {
                        if *label == OUT {
                            return OUT;
                        }
                        let mut codes = labels.codes[*label as usize].clone();
                        codes[at] = code;
                        labels.of(&codes)
                    })
                    .collect(),
            };
            let flows = &leaving[start[cell as usize] as usize..start[cell as usize + 1] as usize];
            for flow in flows {
                let flow = &run.flows[*flow as usize];
                let to_peer = place(flow.to).map(|o| o.tier) == here;
                if here == Some(tier) && !to_peer {
                    continue;
                }
                if parts.fetch_add(mix.len(), Ordering::Relaxed) + mix.len() > MAX_PARTS {
                    return Err(Error::invalid(
                        "this breakdown splits cost into too many parts; use a dimension with \
                         fewer values, or fewer months",
                    ));
                }
                let taken = draw(&mut mix, flow.amount)?;
                let to = &mut held[flow.to as usize];
                for (i, amount) in taken.into_iter().enumerate() {
                    if !amount.is_zero() {
                        to.push((if to_peer { mix[i].0 } else { marked[i] }, amount));
                    }
                }
            }
            if here == Some(tier) {
                let Place::Object(object) = run.cells[cell as usize].place else {
                    continue;
                };
                for (label, amount) in mix {
                    end(Stage::Reached(object), label, amount);
                }
                continue;
            }
            for item in stopped.get(&cell).into_iter().flatten() {
                let item = &run.unallocated[*item];
                let taken = draw(&mut mix, item.amount)?;
                for (label, amount) in marked.iter().zip(taken) {
                    end(Stage::Stopped(item.reason), *label, amount);
                }
            }
        }
    } else {
        // Nothing asks where the cost went, or the model of the period had no such tier.
        for (label, amount) in held.into_iter().flatten() {
            end(Stage::WithoutTier, label, amount);
        }
    }

    let kept = |fact: &Fact| {
        let included = match (analysis.include, fact.stage) {
            (Include::Everything, _) => true,
            (Include::Allocated, stage) => matches!(stage, Stage::Reached(_)),
            (Include::Unallocated, stage) => matches!(stage, Stage::Stopped(_)),
        };
        included
            && analysis
                .filters
                .iter()
                .filter(|f| !f.axis.reads_lines())
                .all(|f| f.keeps(&names.key(&f.axis, run, fact, slots)))
    };
    let mut out: Vec<(Fact, Decimal)> = ended
        .into_iter()
        .map(|((stage, label), amount)| {
            let codes = labels.codes[label as usize].clone();
            (Fact { stage, codes }, amount)
        })
        .filter(|(fact, _)| kept(fact))
        .collect();
    out.sort_by(|(a, _), (b, _)| (a.stage, &a.codes).cmp(&(b.stage, &b.codes)));
    Ok(out)
}

/// Takes an amount out of a mix, each part in proportion to what is left of it.
fn draw(mix: &mut [(u32, Decimal)], amount: Decimal) -> Result<Vec<Decimal>, Error> {
    let left: Decimal = mix.iter().map(|(_, a)| *a).sum();
    let taken: Vec<Decimal> = if left == amount {
        mix.iter().map(|(_, a)| *a).collect()
    } else {
        let sizes: Vec<Decimal> = mix.iter().map(|(_, a)| a.abs()).collect();
        apportion(amount, &sizes).ok_or(Error::Overflow)?
    };
    for ((_, left), taken) in mix.iter_mut().zip(&taken) {
        *left -= *taken;
    }
    Ok(taken)
}

/// The members of one innermost row, and its cells.
type Leaf<'a> = (&'a [u32], &'a [Decimal]);

#[derive(Default)]
struct Members {
    keys: Vec<Key>,
    index: HashMap<Key, u32>,
}

impl Members {
    fn code(&mut self, key: Key) -> u32 {
        if let Some(code) = self.index.get(&key) {
            return *code;
        }
        let code = self.keys.len() as u32;
        self.keys.push(key.clone());
        self.index.insert(key, code);
        code
    }
}

/// Members shown as one row or column.
struct Shown {
    member: Member,
    members: Vec<u32>,
}

/// Looks up what objects and values are called and how they are grouped now.
struct Names<'a> {
    tier: &'a str,
    tier_name: String,
    /// The newest model first.
    models: Vec<&'a Model>,
    /// Values of ledger lines and of cost objects apart: who sees one may not see the other.
    spelling: HashMap<(&'a Axis, String), &'a str>,
}

impl<'a> Names<'a> {
    fn new(runs: &[&'a Run], analysis: &'a Analysis) -> Self {
        let tier = analysis.tier.as_str();
        let mut models: Vec<&Model> = Vec::new();
        for run in runs.iter().rev() {
            if !models.iter().any(|m| std::ptr::eq(*m, &*run.model)) {
                models.push(&run.model);
            }
        }
        let name = models
            .iter()
            .find_map(|m| m.tiers.iter().find(|t| t.id == tier));
        let mut spelling: HashMap<(&Axis, String), &str> = HashMap::new();
        let mut see = |axis: &'a Axis, value: &'a str| {
            spelling
                .entry((axis, fold(value)))
                .and_modify(|v| *v = (*v).min(value.trim()))
                .or_insert(value.trim());
        };
        // Only what is asked for: descriptions can be millions.
        for axis in analysis.axes() {
            match axis {
                Axis::Dimension(id) => runs
                    .iter()
                    .flat_map(|r| &r.batches)
                    .filter_map(|b| b.batch.lines.dimensions.get(id))
                    .flat_map(Column::values)
                    .for_each(|v| see(axis, v)),
                Axis::Attribute(id) => models
                    .iter()
                    .flat_map(|m| m.objects.values())
                    .filter(|o| o.tier == tier)
                    .filter_map(|o| o.dimensions.get(id))
                    .for_each(|v| see(axis, v)),
                _ => {}
            }
        }
        Self {
            tier,
            tier_name: name.map_or(tier.to_string(), |t| t.name.clone()),
            models,
            spelling,
        }
    }

    fn object(&self, id: &str) -> Option<(&'a Model, &'a CostObject)> {
        self.models
            .iter()
            .find_map(|m| m.objects.get(id).map(|o| (*m, o)))
    }

    fn time(&self, axis: &Axis, run: &Run) -> Key {
        let start = self.models[0].settings.fiscal_year_start;
        Key::Value(time_key(axis, run.key.period, start))
    }

    fn key(&self, axis: &Axis, run: &Run, fact: &Fact, slots: &Slots) -> Key {
        if axis.is_time() {
            return self.time(axis, run);
        }
        if let Some((at, slot)) = slots.at(axis) {
            let code = fact.codes[at] as usize;
            // A period that ran without the tier did not stop cost before it.
            let passed = |id: &str| {
                let tiers = &run.model;
                tiers
                    .tier_index(id)
                    .is_some_and(|t| Some(t) < tiers.tier_index(self.tier))
            };
            return match (axis, &slot.keys[code]) {
                (Axis::Through(id), Key::Unallocated) if !passed(id) => Key::WithoutTier,
                (_, key) => key.clone(),
            };
        }
        let object = match fact.stage {
            Stage::Reached(o) => &run.objects[o as usize].id,
            Stage::Stopped(reason) if *axis == Axis::Reason => {
                return Key::Value(reason_id(reason).into());
            }
            Stage::Stopped(_) => return Key::Unallocated,
            Stage::WithoutTier => return Key::WithoutTier,
        };
        let known = self.object(object);
        let value = |v: Option<&String>| match v {
            Some(v) if !v.is_empty() => Key::Value(v.clone()),
            _ => Key::None,
        };
        match axis {
            Axis::Object => Key::Value(object.clone()),
            Axis::Group => {
                let mut top = object;
                // An object that has since moved to another tier stands for itself.
                if let Some((model, o)) = known
                    && o.tier == self.tier
                {
                    let mut at = o;
                    for _ in 0..=crate::model::MAX_DEPTH {
                        let Some(parent) = at.parent.as_ref().and_then(|p| model.objects.get(p))
                        else {
                            break;
                        };
                        at = parent;
                    }
                    top = &at.id;
                }
                Key::Value(top.clone())
            }
            Axis::Category(taxonomy) => value(known.and_then(|(_, o)| o.categories.get(taxonomy))),
            Axis::TopCategory(taxonomy) => {
                let top = known.and_then(|(model, o)| {
                    let id = o.categories.get(taxonomy)?;
                    let path = category_path(model, taxonomy, id);
                    Some(path.into_iter().next().map_or(id.clone(), |c| c.0))
                });
                value(top.as_ref())
            }
            Axis::Attribute(id) => match known.and_then(|(_, o)| o.dimensions.get(id)) {
                Some(v) if !v.trim().is_empty() => Key::Value(fold(v)),
                _ => Key::None,
            },
            // Reached the tier, so there is no reason.
            _ => Key::None,
        }
    }

    fn name(&self, axis: &Axis, key: &Key) -> String {
        let value = match key {
            Key::Value(value) => value,
            Key::Others => return "All others".into(),
            Key::None if *axis == Axis::Reason => return format!("Reached {}", self.tier_name),
            Key::None => return "Without a value".into(),
            Key::Unallocated => {
                let earlier = match axis {
                    Axis::Through(id) => self
                        .models
                        .iter()
                        .find_map(|m| m.tiers.iter().find(|t| t.id == *id)),
                    _ => None,
                };
                let tier = earlier.map_or(&self.tier_name, |t| &t.name);
                return format!("Unallocated before {tier}");
            }
            Key::WithoutTier => return "Periods without this tier".into(),
        };
        match axis {
            Axis::Object | Axis::Group | Axis::Through(_) => self
                .object(value)
                .map_or(value.clone(), |(_, o)| o.name.clone()),
            Axis::Category(taxonomy) | Axis::TopCategory(taxonomy) => {
                let path = self
                    .models
                    .iter()
                    .map(|m| category_path(m, taxonomy, value))
                    .find(|p| !p.is_empty())
                    .unwrap_or_default();
                let names: Vec<&str> = path.iter().map(|(_, name)| name.as_str()).collect();
                if names.is_empty() {
                    value.clone()
                } else {
                    names.join(" / ")
                }
            }
            Axis::Dimension(_) | Axis::Attribute(_) => self
                .spelling
                .get(&(axis, value.clone()))
                .map_or(value.clone(), |v| v.to_string()),
            Axis::Reason => Reason::ALL
                .into_iter()
                .find(|r| reason_id(*r) == value)
                .map_or(value.clone(), |r| r.label().into()),
            _ => value.clone(),
        }
    }

    /// Orders the members of one level and adds together those beyond the limit.
    fn arrange(
        &self,
        axis: &Axis,
        keys: &[Key],
        members: Vec<u32>,
        cells: impl Fn(u32) -> Vec<Decimal>,
        sort: SortBy,
        limit: usize,
    ) -> Vec<Shown> {
        let size = |m: u32| {
            let cells = cells(m);
            match sort {
                SortBy::Change => change(&cells).abs(),
                _ => cells.iter().copied().sum::<Decimal>().abs(),
            }
        };
        let mut listed: Vec<(u32, String, Decimal)> = members
            .into_iter()
            .map(|m| (m, self.name(axis, &keys[m as usize]), size(m)))
            .collect();
        let key = |m: u32| &keys[m as usize];
        if axis.is_time() {
            listed.sort_by(|a, b| key(a.0).cmp(key(b.0)));
        } else {
            listed.sort_by(|a, b| {
                let real = |m: u32| !matches!(key(m), Key::Value(_));
                (real(a.0), std::cmp::Reverse(a.2), &a.1, key(a.0)).cmp(&(
                    real(b.0),
                    std::cmp::Reverse(b.2),
                    &b.1,
                    key(b.0),
                ))
            });
        }
        let real = listed.partition_point(|(m, ..)| matches!(key(*m), Key::Value(_)));
        let mut rest = listed.split_off(real);
        // The rest of one is that one.
        let others = if !axis.is_time() && listed.len() > limit.saturating_add(1) {
            listed.split_off(limit)
        } else {
            vec![]
        };
        if sort == SortBy::Name && !axis.is_time() {
            listed.sort_by_key(|(_, name, _)| fold(name));
        }
        let one = |(m, name, _): (u32, String, Decimal)| Shown {
            member: Member {
                key: key(m).clone(),
                name,
            },
            members: vec![m],
        };
        let mut out: Vec<Shown> = listed.into_iter().map(one).collect();
        if !others.is_empty() {
            out.push(Shown {
                member: Member {
                    key: Key::Others,
                    name: format!("{} others", others.len()),
                },
                members: others.into_iter().map(|(m, ..)| m).collect(),
            });
        }
        rest.sort_by(|a, b| key(a.0).cmp(key(b.0)));
        out.extend(rest.into_iter().map(one));
        out
    }

    fn rows(
        &self,
        analysis: &Analysis,
        members: &[Members],
        leaves: &[Leaf],
        above: &mut Vec<Key>,
        out: &mut Vec<PivotRow>,
    ) {
        let depth = above.len();
        let axis = &analysis.rows[depth];
        let mut by_member: BTreeMap<u32, Vec<Leaf>> = BTreeMap::new();
        for leaf in leaves {
            by_member.entry(leaf.0[depth]).or_default().push(*leaf);
        }
        let sums: BTreeMap<u32, Vec<Decimal>> = by_member
            .iter()
            .map(|(m, leaves)| {
                let mut sum = vec![Decimal::ZERO; leaves[0].1.len()];
                leaves.iter().for_each(|(_, cells)| add(&mut sum, cells));
                (*m, sum)
            })
            .collect();
        let limit = analysis.top.map_or(usize::MAX, |t| t as usize);
        let order = self.arrange(
            axis,
            &members[depth].keys,
            by_member.keys().copied().collect(),
            |m| sums[&m].clone(),
            analysis.sort,
            limit,
        );
        for shown in order {
            let mut cells = vec![Decimal::ZERO; leaves[0].1.len()];
            for m in &shown.members {
                add(&mut cells, &sums[m]);
            }
            // Below cost that is not on an object there is nothing more to tell of objects, but
            // there may be of its lines.
            let key = shown.member.key.clone();
            let is_parent = depth + 1 < analysis.rows.len() && key != Key::Others;
            out.push(PivotRow {
                depth,
                member: shown.member,
                above: above.clone(),
                is_parent,
                cells,
            });
            if is_parent {
                above.push(key);
                self.rows(analysis, members, &by_member[&shown.members[0]], above, out);
                above.pop();
            }
        }
    }
}

/// From the topmost category to this one, as id and name.
fn category_path(model: &Model, taxonomy: &str, id: &Id) -> Vec<(Id, String)> {
    let Some(taxonomy) = model.taxonomies.iter().find(|t| t.id == taxonomy) else {
        return vec![];
    };
    let mut out = Vec::new();
    let mut at = Some(id);
    while let Some(category) = at.and_then(|id| taxonomy.categories.iter().find(|c| c.id == *id)) {
        out.push((category.id.clone(), category.name.clone()));
        at = category
            .parent
            .as_ref()
            .filter(|_| out.len() <= crate::model::MAX_DEPTH);
    }
    out.reverse();
    out
}

fn time_key(axis: &Axis, period: Period, start: u8) -> String {
    let year = period.fiscal_year(start);
    let prefix = if start > 1 { "FY" } else { "" };
    match axis {
        Axis::Year => format!("{prefix}{year}"),
        Axis::Quarter => format!("{prefix}{year} Q{}", period.fiscal_quarter(start)),
        _ => period.to_string(),
    }
}

/// As written in files, which is how a reason is named in a filter.
fn reason_id(reason: Reason) -> &'static str {
    match reason {
        Reason::NoMatch => "no_match",
        Reason::Excluded => "excluded",
        Reason::NoRule => "no_rule",
        Reason::NoTarget => "no_target",
        Reason::UnknownValue => "unknown_value",
        Reason::MissingDriver => "missing_driver",
        Reason::NegativeDriver => "negative_driver",
        Reason::AboveAvailable => "above_available",
        Reason::HeldBack => "held_back",
    }
}
