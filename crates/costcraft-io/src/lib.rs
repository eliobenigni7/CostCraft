//! Everything CostCraft reads and writes: the native file, imports, exports, proposals, samples.

mod disk;
mod error;
mod export;
mod import;
mod native;
mod proposal;
mod sample;
mod table;
mod template;

pub use error::Error;
pub use export::{export_csv, export_xlsx};
pub use import::{
    Guess, ImportOptions, Imported, Inspection, SourceFile, import, import_objects,
    import_taxonomy, inspect, read_source,
};
pub use native::{Opened, Stamp, open, save};
pub use proposal::{Proposal, read_proposal, write_proposal};
pub use sample::{sample_document, write_sample_sources};
pub use template::{read_template, write_template};

/// The current time in UTC, as `2026-03-31T14:05:09Z`.
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
