//! Changes an agent or a colleague proposes, as a JSON file beside the document (ADR 0010).

use std::io::Write;
use std::path::Path;

use costcraft_core::{Command, Document};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::disk::{commit_new, file_error, read_capped, stage};

const MAX_SIZE: u64 = 16 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub title: String,
    pub author: String,
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    /// What the author looked at and could not settle.
    #[serde(default)]
    pub unsure: Vec<String>,
    /// The document revision it was prepared on.
    pub revision: u64,
    /// The name in the settings of that document; blank in proposals that do not say.
    #[serde(default)]
    pub model: String,
    pub commands: Vec<Command>,
}

impl Proposal {
    /// Why this may not fit the document any more, or never did. Absent when nothing changed.
    pub fn doubt(&self, document: &Document) -> Option<String> {
        let name = &document.state().model.settings.name;
        if !self.model.is_empty() && self.model != *name {
            return Some(format!(
                "the proposal was prepared for \"{}\", and this document is \"{name}\"",
                self.model
            ));
        }
        (self.revision != document.revision()).then(|| {
            format!(
                "the proposal was prepared on revision {} and the document is at {}",
                self.revision,
                document.revision()
            )
        })
    }
}

pub fn read_proposal(path: &Path) -> Result<Proposal, Error> {
    serde_json::from_slice(&read_capped(path, MAX_SIZE)?)
        .map_err(|e| Error::Format(format!("{} is not a proposal: {e}", path.display())))
}

/// Refuses to overwrite an existing file.
pub fn write_proposal(proposal: &Proposal, path: &Path) -> Result<(), Error> {
    let text = serde_json::to_vec_pretty(proposal)
        .map_err(|e| Error::Format(format!("the proposal cannot be written: {e}")))?;
    if text.len() as u64 > MAX_SIZE {
        return Err(Error::Format("the proposal is larger than 16 MiB".into()));
    }
    let (temp, ()) = stage(path, |out| out.write_all(&text).map_err(file_error(path)))?;
    commit_new(temp, path)
}
