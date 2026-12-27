//! The cost model, the commands that change it and the engine that allocates cost through it.
//!
//! Terms follow `GLOSSARY.md`; behaviour follows `docs/adr/`. This crate does no I/O.

mod analysis;
mod command;
mod decimal;
mod document;
mod engine;
mod error;
mod model;
mod period;
mod report;
mod saved;
mod starter;
mod state;
mod trace;

pub use analysis::{
    Analysis, Axis, Filter, Include, Key, MAX_ROW_AXES, Member, Pivot, PivotRow, Series, SortBy,
    filter_words, pivot, pivot_lines,
};
pub use command::{Command, MetricValue};
pub use decimal::{Decimal, apportion, deliver};
pub use document::{Document, JournalEntry, Outcome};
pub use engine::{Cell, Flow, Place, Reason, RuleRef, Run, RunKey, Unallocated, Warning, run};
pub use error::Error;
pub use model::*;
pub use period::Period;
pub use report::*;
pub use saved::{Against, Answer, Chart, Figure, Report, Show, series_name, standard_reports};
pub use starter::{starter_model, starter_taxonomy};
pub use state::*;
pub use trace::{LineShare, Trace, TraceStep, TraceTarget, trace, trace_all};
