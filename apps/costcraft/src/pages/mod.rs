//! One file per page. A page keeps its own selection and asks for changes through `Cx`.

pub mod compare;
pub mod drivers;
pub mod flow;
pub mod history;
pub mod ledger;
pub mod model;
pub mod overview;
pub mod proposals;
pub mod reports;
pub mod results;
pub mod rules;
pub mod scenarios;
pub mod shell;
pub mod start;
pub mod unallocated;

#[derive(Default)]
pub struct Pages {
    pub overview: overview::Overview,
    pub flow: flow::FlowPage,
    pub results: results::ResultsPage,
    pub reports: reports::Reports,
    pub compare: compare::Compare,
    pub unallocated: unallocated::UnallocatedPage,
    pub ledger: ledger::Ledger,
    pub model: model::ModelPage,
    pub rules: rules::Rules,
    pub drivers: drivers::Drivers,
    pub scenarios: scenarios::Scenarios,
    pub proposals: proposals::Proposals,
    pub history: history::History,
}

impl Pages {
    /// Edits typed into a form and not applied yet.
    pub fn pending(&self) -> usize {
        self.rules.pending() + self.model.pending() + self.reports.pending()
    }
}

/// Says when what is edited here does not touch the figures on screen.
pub fn closed_note(ui: &mut egui::Ui, cx: &crate::app::Cx) {
    let view = cx.view;
    if view.scenario.is_none() && cx.doc.state().is_closed(&view.version, view.to) {
        crate::widgets::weak(
            ui,
            format!(
                "{} is closed and keeps the model, drivers and lines it had then. Reopen it from \
                 the period menu to let changes here reach it.",
                view.to
            ),
        );
        ui.add_space(6.0);
    }
}
