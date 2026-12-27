//! One open file: its state, what can be undone and who changed what.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::*;

// ponytail: 200 whole-state copies; large parts are shared, so raise it if users run out.
const UNDO_LIMIT: usize = 200;

#[derive(Debug, Clone)]
pub struct Document {
    state: State,
    undo: Vec<(String, State)>,
    redo: Vec<(String, State)>,
    journal: Vec<JournalEntry>,
    revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEntry {
    /// The revision the change produced.
    pub revision: u64,
    pub at: String,
    pub author: String,
    pub changes: Vec<String>,
}

/// What a change did besides what was asked.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Outcome {
    pub revision: u64,
    /// Such as a new cost object that joined a rule through its condition.
    pub notices: Vec<String>,
}

impl Document {
    pub fn new(model: Model) -> Self {
        Self::restore(State::new(model), vec![], 0).expect("a new model is valid")
    }

    /// Rebuilds a document from a file.
    pub fn restore(state: State, journal: Vec<JournalEntry>, revision: u64) -> Result<Self, Error> {
        let mut problems = state.problems();
        problems.extend(state.file_problems());
        if revision > u64::from(u32::MAX) {
            problems.push(format!("revision {revision} is not plausible"));
        }
        if !problems.is_empty() {
            return Err(Error::Invalid(problems));
        }
        Ok(Self {
            state,
            undo: vec![],
            redo: vec![],
            journal,
            revision,
        })
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Grows with every change, undo included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn journal(&self) -> &[JournalEntry] {
        &self.journal
    }

    /// Applies all commands as one undoable change, or none of them.
    ///
    /// `at` is a timestamp supplied by the caller. With `expected`, the change is refused if the
    /// document is no longer at that revision.
    pub fn apply(
        &mut self,
        commands: Vec<Command>,
        author: &str,
        at: &str,
        expected: Option<u64>,
    ) -> Result<Outcome, Error> {
        if let Some(expected) = expected.filter(|e| *e != self.revision) {
            return Err(Error::Conflict {
                expected,
                actual: self.revision,
            });
        }
        let changes: Vec<String> = commands.iter().map(Command::describe).collect();
        if changes.is_empty() {
            return Ok(Outcome {
                revision: self.revision,
                notices: vec![],
            });
        }
        let mut next = self.state.clone();
        for command in commands {
            next.apply_one(command, author, at)?;
        }
        let problems = next.problems();
        if !problems.is_empty() {
            return Err(Error::Invalid(problems));
        }
        let notices = membership_changes(&self.state.model, &next.model);
        let label = match changes.as_slice() {
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} and {} more", rest.len()),
            [] => unreachable!(),
        };
        let previous = std::mem::replace(&mut self.state, next);
        self.undo.push((label, previous));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.record(changes, author, at);
        Ok(Outcome {
            revision: self.revision,
            notices,
        })
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|(label, _)| label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|(label, _)| label.as_str())
    }

    /// Returns false when there is nothing to undo.
    pub fn undo(&mut self, author: &str, at: &str) -> bool {
        let Some((label, state)) = self.undo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.state, state);
        self.record(vec![format!("Undo: {label}")], author, at);
        self.redo.push((label, current));
        true
    }

    /// Returns false when there is nothing to redo.
    pub fn redo(&mut self, author: &str, at: &str) -> bool {
        let Some((label, state)) = self.redo.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.state, state);
        self.record(vec![format!("Redo: {label}")], author, at);
        self.undo.push((label, current));
        true
    }

    fn record(&mut self, changes: Vec<String>, author: &str, at: &str) {
        self.revision += 1;
        self.journal.push(JournalEntry {
            revision: self.revision,
            at: at.to_string(),
            author: author.to_string(),
            changes,
        });
    }
}

/// Which objects joined or left unchanged rules that select by condition.
fn membership_changes(before: &Model, after: &Model) -> Vec<String> {
    let members = |model: &Model| {
        let mut out: BTreeMap<(Id, &'static str), (String, String, BTreeSet<Id>)> = BTreeMap::new();
        for rule in &model.allocation_rules {
            let Some(at) = model.tier_index(&rule.tier) else {
                continue;
            };
            let mut add = |role, tier: &str, selection: &Selection| {
                if !matches!(selection, Selection::List(_)) {
                    let ids = model
                        .select(tier, selection)
                        .into_iter()
                        .map(|o| o.id.clone());
                    let key = (rule.id.clone(), role);
                    out.insert(
                        key,
                        (rule.name.clone(), format!("{selection:?}"), ids.collect()),
                    );
                }
            };
            add("source", &rule.tier, &rule.sources);
            let next = at + usize::from(rule.reach == Reach::NextTier);
            if let (Method::Driver { targets, .. }, Some(tier)) =
                (&rule.method, model.tiers.get(next))
            {
                add("target", &tier.id, targets);
            }
        }
        out
    };
    let (before, after) = (members(before), members(after));
    let mut notices = Vec::new();
    for ((rule, role), (name, selection, now)) in &after {
        let Some((_, same, then)) = before.get(&(rule.clone(), *role)) else {
            continue;
        };
        if same != selection {
            continue;
        }
        for id in now.difference(then) {
            notices.push(format!("\"{id}\" joins rule \"{name}\" as a {role}"));
        }
        for id in then.difference(now) {
            notices.push(format!("\"{id}\" leaves rule \"{name}\" as a {role}"));
        }
    }
    notices
}
