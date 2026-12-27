//! The CostCraft workbench. The window is in `main.rs`; everything else is here, so that tests
//! can drive it without one.

mod app;
mod editors;
mod files;
mod import;
mod jobs;
mod pages;
mod results;
mod sheet;
mod theme;
mod trace;
mod widgets;

pub use app::{App, Page};
pub use files::{Dialogs, data_dir};
pub use jobs::busy;
