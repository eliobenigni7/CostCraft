//! Models without a client's data, to start the next file from (ADR 0010).

use std::io::Write;
use std::path::Path;

use costcraft_core::Model;
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::disk::{commit, file_error, read_capped, stage};

const VERSION: u32 = 1;
const MAX_SIZE: u64 = 64 << 20;

#[derive(Serialize, Deserialize)]
struct Envelope {
    costcraft_template: u32,
    model: Model,
}

/// Writes the model as a template and returns what was left out, then every value that rules
/// still contain, for the user to check.
pub fn write_template(
    model: &Model,
    keep_objects: bool,
    path: &Path,
) -> Result<(Vec<String>, Vec<String>), Error> {
    let (model, dropped) = model.template(keep_objects);
    let values = model.rule_values().into_iter().collect();
    let envelope = Envelope {
        costcraft_template: VERSION,
        model,
    };
    let text = serde_json::to_vec_pretty(&envelope)
        .map_err(|e| Error::Format(format!("the template cannot be written: {e}")))?;
    let (temp, ()) = stage(path, |out| out.write_all(&text).map_err(file_error(path)))?;
    commit(temp, path)?;
    Ok((dropped, values))
}

pub fn read_template(path: &Path) -> Result<Model, Error> {
    let envelope: Envelope = serde_json::from_slice(&read_capped(path, MAX_SIZE)?)
        .map_err(|e| Error::Format(format!("{} is not a template: {e}", path.display())))?;
    if envelope.costcraft_template != VERSION {
        return Err(Error::Format(format!(
            "{} needs a newer CostCraft",
            path.display()
        )));
    }
    let problems = envelope.model.problems();
    if !problems.is_empty() {
        return Err(costcraft_core::Error::Invalid(problems).into());
    }
    Ok(envelope.model)
}
