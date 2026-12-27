//! What a consultant does with it, by the names on screen.

mod common;

use common::{Window, window, window_in};
use costcraft_app::Page;
use costcraft_core::{Against, Axis, Chart, Command, Include, Key, Reason, Report};
use costcraft_io::{Proposal, write_proposal, write_sample_sources};
use egui::Theme;
use egui_kittest::kittest::{NodeT, Queryable};

const SIZE: [f32; 2] = [1440.0, 900.0];

/// What the top bar says is unallocated.
fn unallocated(window: &Window) -> String {
    let harness = &window.harness;
    let node = harness.get_by_label_contains("Unallocated cost ");
    node.accesskit_node().label().unwrap()
}

fn revision(window: &Window) -> u64 {
    window.app().session.as_ref().unwrap().doc.revision()
}

/// The sample, saved as `model.costcraft` in the window's folder.
fn saved_sample(answers: &[&str]) -> Window {
    let mut all = vec!["model.costcraft"];
    all.extend(answers);
    let mut window = Window::sample_at(SIZE, Theme::Light, &all);
    window.press(egui::Modifiers::COMMAND, egui::Key::S);
    assert!(window.folder.path().join("model.costcraft").exists());
    window
}

#[test]
fn a_figure_is_traced_to_its_ledger_lines() {
    let mut window = Window::sample();
    window.page("Results");
    window.click("Trace cost of Research");
    assert!(window.app().trace.is_open());
    assert!(window.has("How it got here"));
    window.shot("flow-trace");
    window.page("Flow");
    window.shot("flow-trace-over-flow");
}

#[test]
fn a_closed_month_without_a_tier_stands_apart() {
    let mut window = Window::sample();
    window.click("Period: 2026-03");
    window.click("From 2026-01");
    window.page("Results");
    window.click("Trace cost of Research");
    assert!(window.has("2026-01: "));
    window.shot("flow-trace-months");
    window.click("Close the trace");

    window.page("Model");
    window.click("Tiers");
    window.fill("New tier", "Markets");
    window.click("Add");
    window.page("Overview");
    assert!(window.has("Periods without this tier"));
    window.shot("flow-without-tier");
    window.page("Compare");
    window.shot("flow-without-tier-compare");
}

#[test]
fn an_unknown_name_is_settled_where_it_stopped() {
    let mut window = Window::sample();
    let before = unallocated(&window);
    window.page("Unallocated");
    let fix = window
        .harness
        .get_by_label_contains("Name it…")
        .accesskit_node()
        .label()
        .unwrap();
    window.click(&fix);
    window.click("Cost object: none");
    window.shot("flow-unknown");
    window.fill("Search", "websh");
    window.click("Webshop");
    window.click("Add this name");
    assert_ne!(before, unallocated(&window));
    let results = window.app().figures().unwrap();
    assert!(
        results
            .unallocated
            .iter()
            .all(|u| u.reason != Reason::UnknownValue)
    );
}

#[test]
fn a_rule_is_edited_undone_saved_and_reopened() {
    let mut window = Window::sample_at(SIZE, Theme::Light, &["model.costcraft", "model.costcraft"]);
    let before = unallocated(&window);
    window.page("Rules");
    window.click("Rule Own staff by team");
    window.shot("flow-rule");
    window.click("Remove");
    let after = unallocated(&window);
    assert_ne!(before, after);
    window.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(before, unallocated(&window));

    window.click("Rule Own staff by team");
    window.fill("Rule name", "Staff by team");
    window.click("Apply");
    assert!(window.app().message.is_none());
    window.press(egui::Modifiers::COMMAND, egui::Key::S);
    let model = window.model();
    assert!(!window.app().session.as_ref().unwrap().is_dirty());

    window.click("File");
    window.click("Open…");
    assert_eq!(model, window.model());
    assert!(
        model
            .allocation_rules
            .iter()
            .any(|r| r.name == "Staff by team")
    );
    assert_eq!(before, unallocated(&window));
}

#[test]
fn a_scenario_takes_the_edits_and_leaves_the_model_alone() {
    let mut window = Window::sample();
    let before = unallocated(&window);
    let model = window.model();
    window.page("Scenarios");
    window.click("New scenario…");
    window.fill("Name of the scenario", "Without fines");
    window.click("Create and activate");
    window.page("Rules");
    window.click("Rule Own staff by team");
    window.click("Remove");
    assert!(window.has("Scenario: Without fines"));
    assert_eq!(model, window.model());
    let changed = unallocated(&window);
    assert_ne!(before, changed);
    window.shot("flow-scenario");
    window.page("Scenarios");
    window.shot("flow-scenario-list");
    window.click("Leave scenario");
    assert_eq!(before, unallocated(&window));
}

#[test]
fn a_ledger_is_imported_through_the_wizard() {
    let folder = tempfile::tempdir().unwrap();
    write_sample_sources(folder.path()).unwrap();
    let mut window = window_in(folder, SIZE, Theme::Light, &["ledger-2026-04.csv"]);
    window.click("Explore the sample");
    let before = revision(&window);
    window.page("Ledger");
    window.click("Import a ledger…");
    window.click("Choose a file…");
    window.shot("flow-import");
    window.click("Check the file");
    window.shot("flow-import-checked");
    let go = window
        .harness
        .get_by(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label()
                    .is_some_and(|l| l.starts_with("Import ") && l.ends_with("lines"))
        })
        .accesskit_node()
        .label()
        .unwrap();
    window.click(&go);
    assert_eq!(revision(&window), before + 1);
    let app = window.app();
    let state = app.session.as_ref().unwrap().doc.state();
    let batch = state.batches.last().unwrap();
    assert_eq!(batch.period.to_string(), "2026-04");
    assert_eq!(batch.lines.len(), 1500);
    window.shot("flow-imported");
}

#[test]
fn a_proposal_is_approved_and_put_away() {
    let mut window = saved_sample(&[]);
    let folder = window.folder.path().join("model.proposals");
    std::fs::create_dir_all(&folder).unwrap();
    let rule = window.model().assignment_rules[0].id.clone();
    let proposal = Proposal {
        title: "Count fines as cost".into(),
        author: "Ledger assistant".into(),
        reason: "The rule leaves out fines that the steering group wants to see.".into(),
        evidence: vec!["One rule excludes account 6800".into()],
        unsure: vec!["Whether earlier months should follow".into()],
        revision: revision(&window),
        model: window.model().settings.name,
        commands: vec![Command::RemoveAssignmentRule { id: rule }],
    };
    write_proposal(&proposal, &folder.join("fines.json")).unwrap();
    let stray = Proposal {
        title: "Meant for others".into(),
        model: "Another company".into(),
        ..proposal
    };
    write_proposal(&stray, &folder.join("stray.json")).unwrap();
    let (count, before) = (window.model().assignment_rules.len(), revision(&window));
    window.page("Proposals");
    window.click("Proposal Meant for others");
    assert!(window.has("prepared for \"Another company\""));
    assert!(window.has("Approve anyway"));
    window.click("Proposal Count fines as cost");
    // The total stays, and yet the fines stop for another reason.
    assert!(window.has("Unallocated: No match"));
    assert!(window.has("Unallocated: Excluded by choice"));
    assert!(window.has("+4,372.05"));
    // The top bar shows the same total.
    let totals = window.harness.query_all_by_label("107,067.00").count();
    assert!(totals >= 2, "one figure is rounded in two ways");
    window.shot("flow-proposal");
    window.click("Approve");
    assert_eq!(window.model().assignment_rules.len(), count - 1);
    assert_eq!(revision(&window), before + 1);
    let doc = &window.app().session.as_ref().unwrap().doc;
    let author = &doc.journal().last().unwrap().author;
    assert!(author.starts_with("Ledger assistant, approved by "));
    assert!(folder.join("done").join("fines.json").exists());
    window.page("History");
    window.shot("flow-history");
}

#[test]
fn figures_are_exported_and_a_full_folder_is_refused() {
    let mut window = saved_sample(&[".", "tables", "book.xlsx"]);
    window.page("Results");
    window.click("Export to CSV…");
    assert!(window.has("Not exported"));
    window.shot("flow-export-refused");
    window.click("Export to CSV…");
    let tables = window.folder.path().join("tables");
    assert!(std::fs::read_dir(tables).unwrap().count() > 3);
    window.click("Export to Excel…");
    assert!(window.folder.path().join("book.xlsx").exists());
}

#[test]
fn unsaved_changes_are_asked_about() {
    let mut window = saved_sample(&[]);
    window.page("Rules");
    window.click("Rule Own staff by team");
    window.click("Remove");
    let changed = revision(&window);
    window.press(egui::Modifiers::COMMAND, egui::Key::N);
    assert!(window.has("Save your changes first?"));
    window.shot("flow-unsaved");
    window.click("Cancel");
    assert_eq!(revision(&window), changed);

    window.close();
    assert!(window.has("Save your changes first?"));
    window.click("Save");
    let kept = costcraft_io::open(&window.folder.path().join("model.costcraft")).unwrap();
    assert_eq!(*kept.document.state().model, window.model());

    window.press(egui::Modifiers::COMMAND, egui::Key::N);
    window.fill("Name", "Second");
    window.click("Create");
    assert_eq!(window.model().settings.name, "Second");
}

#[test]
fn a_closed_period_keeps_its_figures() {
    let mut window = Window::sample();
    let before = unallocated(&window);
    window.click("Period: 2026-03");
    window.shot("flow-period");
    window.click("Close 2026-03…");
    window.shot("flow-closing");
    window.click("Close period");
    window.page("Rules");
    window.click("Rule Own staff by team");
    window.click("Remove");
    assert_eq!(before, unallocated(&window));
    window.shot("flow-closed");
    window.click("Period: 2026-03 closed");
    window.click("Reopen 2026-03…");
    assert!(window.has("Reopen "));
    window.click("Reopen period");
    assert_ne!(before, unallocated(&window));
}

#[test]
fn a_file_changed_on_disk_is_not_overwritten() {
    let mut window = saved_sample(&["copy.costcraft"]);
    let path = window.folder.path().join("model.costcraft");
    let other = costcraft_io::sample_document(10);
    costcraft_io::save(&other, &path, None).unwrap();
    let theirs = std::fs::read(&path).unwrap();
    window.page("Rules");
    window.click("Rule Own staff by team");
    window.click("Remove");
    window.press(egui::Modifiers::COMMAND, egui::Key::S);
    assert!(window.has("The file on disk is another one"));
    window.shot("flow-changed-on-disk");
    window.click("Save as a copy…");
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    let copy = costcraft_io::open(&window.folder.path().join("copy.costcraft")).unwrap();
    assert_eq!(*copy.document.state().model, window.model());
}

#[test]
fn work_left_by_a_crash_is_offered_again() {
    let mut crashed = Window::sample();
    crashed.page("Rules");
    crashed.click("Rule Own staff by team");
    crashed.click("Remove");
    crashed.copy_now();
    let model = crashed.model();
    // The process is gone; its folder stays.
    let Window { harness, folder } = crashed;
    drop(harness);
    let mut window = window_in(folder, SIZE, Theme::Light, &[]);
    assert!(window.has("Unsaved work was found"));
    window.shot("flow-leftovers");
    window.click("Restore Never saved");
    assert_eq!(model, window.model());
    assert!(window.app().session.as_ref().unwrap().is_dirty());
    let kept = window.folder.path().join("data").join("recovery");
    let copies = std::fs::read_dir(kept).unwrap().flatten();
    assert!(
        copies
            .map(|f| f.path())
            .any(|p| p.extension().is_some_and(|e| e == "costcraft"))
    );
}

#[test]
fn a_new_model_starts_empty_and_can_be_built() {
    let mut window = window(SIZE, Theme::Dark, &[]);
    window.click("New…");
    window.fill("Name", "Trial");
    window.click("Create");
    assert_eq!(window.app().page, Page::Ledger);
    window.shot("flow-new");
    window.page("Model");
    window.click("New cost object");
    window.fill("Name", "Data centre");
    window.shot("flow-new-object");
    window.click("Apply");
    assert!(window.model().objects.contains_key("data-centre"));
    window.click("Tiers");
    window.shot("flow-tiers");
}

fn reports(window: &Window) -> Vec<Report> {
    let session = window.app().session.as_ref().unwrap();
    session.doc.state().reports.clone()
}

/// The only name on screen that starts like this.
fn full_name(window: &Window, start: &str) -> String {
    let nodes = window.harness.query_all_by_label_contains(start);
    let names: Vec<String> = nodes
        .filter_map(|n| n.accesskit_node().label())
        .filter(|n| n.starts_with(start))
        .collect();
    assert_eq!(names.len(), 1, "{start}: {names:?}");
    names[0].clone()
}

/// Picks from a list of choices.
fn pick(window: &mut Window, list: &str, choice: &str) {
    let combo = egui::accesskit::Role::ComboBox;
    window
        .harness
        .get_by_role_and_label(combo, list)
        .click_accesskit();
    window.settle();
    let option = window
        .harness
        .query_all_by_label(choice)
        .last()
        .unwrap_or_else(|| panic!("{choice} is not in {list}"));
    option.click_accesskit();
    window.settle();
}

#[test]
fn a_question_is_built_drilled_into_and_kept() {
    let mut window = Window::sample_at(SIZE, Theme::Light, &["model.costcraft", "model.costcraft"]);
    let before = reports(&window);
    window.page("Reports");
    window.click("New report");
    assert!(window.has("Not saved yet"));
    window.shot("flow-report-new");
    window.click("Add a level");
    window.click("Then by Vendor");
    window.shot("flow-report-levels");
    window.click("Collapse Consumer instruments");
    window.click("Expand Consumer instruments");
    window.click("Collapse all");

    // Down to the ledger lines of one figure.
    let figure = full_name(&window, "Research, Cost: ");
    let amount = figure.rsplit(' ').next().unwrap().to_string();
    window.click(&figure);
    window.shot("flow-report-menu");
    window.click("Show ledger lines");
    assert!(window.app().trace.is_open());
    assert!(window.has(&format!("{amount} EUR")));
    window.shot("flow-report-lines");
    window.click("Close the trace");

    // The parts add up to the figure that was broken down, but for its rounding to a total.
    window.click(&figure);
    window.click("Break down by Applications");
    assert!(window.has("Change filter Business units: Research"));
    let total = full_name(&window, "Total, Cost: ");
    let value = |text: &str| -> f64 {
        let digits = text.rsplit(' ').next().unwrap().replace(',', "");
        digits.parse().unwrap()
    };
    assert!((value(&total) - value(&amount)).abs() < 0.011, "{total}");
    window.shot("flow-report-drilled");
    window.click("Back");
    assert!(!window.has("Change filter"));
    window.click(&figure);
    window.click("Leave out Research");
    assert!(window.has("Change filter Business units: all but Research"));
    window.click("Remove filter Business units: all but Research");

    // Other pages do not lose it, and it is no change to the file yet.
    window.page("Overview");
    window.page("Reports");
    assert!(window.has("Collapse Consumer instruments"));
    window.click("All reports");
    assert_eq!(reports(&window), before);
    window.click("Open report Business units by vendor");
    window.fill("Report name", "Vendors of each unit");
    window.click("Save report");
    assert!(window.has("Saved in this file"));
    let mine = reports(&window).pop().unwrap();
    assert_eq!(mine.name, "Vendors of each unit");
    assert_eq!(mine.id, "vendors-of-each-unit");
    assert_eq!(mine.analysis.rows[0], Axis::Object);

    // An edit of a saved report waits for its own save.
    pick(&mut window, "Which cost to count", "unallocated cost only");
    assert!(window.has("Edited: the saved report stays"));
    assert_eq!(reports(&window).last(), Some(&mine));
    window.click("Discard changes");
    assert!(window.has("Saved in this file"));

    window.press(egui::Modifiers::COMMAND, egui::Key::S);
    window.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert_eq!(reports(&window), before);
    window.click("File");
    window.click("Open…");
    window.click("Discard");
    assert_eq!(reports(&window).last(), Some(&mine));
}

#[test]
fn a_report_compares_with_the_plan_and_the_months_before() {
    let mut window = Window::sample();
    window.page("Reports");
    window.click("New report");
    let columns = "Columns or comparison";
    pick(&mut window, columns, "against Budget 2026");
    assert!(window.has("Research, Actuals, 2026-03: "));
    window.shot("flow-report-plan");
    // The side before is explained by its own ledger lines.
    let plan = full_name(&window, "Research, Budget 2026");
    let amount = plan.rsplit(' ').next().unwrap().to_string();
    window.click(&plan);
    window.click("Show ledger lines");
    assert!(window.has("Budget 2026, 2026-03"));
    assert!(window.has(&format!("{amount} EUR")));
    window.click("Close the trace");
    pick(&mut window, columns, "against the months before");
    window.click("Save report");
    let mine = reports(&window).pop().unwrap();
    assert_eq!(mine.against, Some(Against::PreviousPeriods));
    pick(&mut window, columns, "in columns by vendor");
    window.shot("flow-report-many-columns");
    window.click("Save as new");
    assert_eq!(reports(&window).last().unwrap().against, None);
    assert_eq!(reports(&window)[reports(&window).len() - 2], mine);
}

#[test]
fn a_filter_is_picked_from_members_and_their_cost() {
    let mut window = Window::sample();
    window.page("Reports");
    window.click("New report");
    window.click("Add a filter");
    window.shot("flow-report-filter-menu");
    window.click("Filter by Vendor");
    window.click("All but these");
    window.fill("Search members", "nimbus");
    window.click("Nimbus Cloud");
    window.shot("flow-report-filter");
    window.click("Apply filter");
    assert!(window.has("Change filter Vendor: all but Nimbus Cloud"));
    window.click("Save report");
    let mine = reports(&window).pop().unwrap();
    assert!(mine.analysis.filters[0].except);
    let key = Key::Value("nimbus cloud".into());
    assert_eq!(mine.analysis.filters[0].keys, [key]);
}

/// The taxonomy that comes with CostCraft.
fn starter() -> String {
    costcraft_core::starter_taxonomy().name
}

#[test]
fn the_board_is_filled_ordered_and_explains_a_broken_report() {
    let mut window = Window::sample();
    window.page("Reports");
    while let Some(report) = reports(&window).pop() {
        window.click(&format!("More for {}", report.name));
        window.click("Remove");
    }
    assert!(window.has("No reports yet"));
    window.shot("flow-reports-none");
    let start = revision(&window);
    window.click("Add the standard reports");
    let standard = reports(&window);
    assert!(standard.len() >= 4);
    window.press(egui::Modifiers::COMMAND, egui::Key::Z);
    assert!(reports(&window).is_empty(), "one change from {start}");
    window.press(egui::Modifiers::COMMAND, egui::Key::Y);
    assert_eq!(reports(&window), standard);

    window.click(&format!("More for {}", standard[0].name));
    window.click("Move later");
    assert_eq!(reports(&window)[1], standard[0]);
    window.click(&format!("Open report {}", standard[0].name));
    pick(&mut window, "Kind of chart", "none");
    window.click("Save report");
    assert_eq!(reports(&window)[1].chart, Chart::None, "it keeps its place");
    window.click("All reports");
    window.shot("flow-reports-table");

    // What it is broken down by goes: the report says so, and can be mended.
    window.page("Model");
    window.click("Taxonomies");
    if window.has("Add the CostCraft starter") {
        window.click("Add the CostCraft starter");
    }
    window.page("Reports");
    window.click("New report");
    pick(&mut window, "Tier of the report", "Cost items");
    pick(
        &mut window,
        "Rows, level 1",
        &format!("{}, top level", starter()),
    );
    window.fill("Report name", "By category");
    window.click("Save report");
    window.page("Model");
    let remove = full_name(&window, "Remove taxonomy ");
    window.click(&remove);
    window.page("Reports");
    assert!(window.has("This report cannot be read"));
    window.shot("flow-report-broken-open");
    window.click("All reports");
    window.harness.set_size(egui::vec2(1440.0, 1500.0));
    window.settle();
    window.shot("flow-report-broken");
    window.click("Edit report By category");
    pick(&mut window, "Rows, level 1", "Cost items");
    assert!(!window.has("This report cannot be read"));
    window.click("Save report");
}

#[test]
fn reports_are_delivered() {
    let answers = [
        "all.html",
        "all.xlsx",
        "one.html",
        "one.csv",
        "missing/one.csv",
    ];
    let mut window = Window::sample_at(SIZE, Theme::Light, &answers);
    let names: Vec<String> = reports(&window).into_iter().map(|r| r.name).collect();
    window.page("Reports");
    window.click("Deliver…");
    window.shot("flow-reports-deliver");
    window.click("Web page to read or print…");
    let folder = window.folder.path().to_path_buf();
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    let html = read("all.html");
    assert!(names.iter().all(|n| html.contains(n.as_str())));
    window.click("Deliver…");
    window.click("Excel workbook…");
    assert!(
        std::fs::read(folder.join("all.xlsx"))
            .unwrap()
            .starts_with(b"PK")
    );

    // One report is delivered as it is on screen, saved or not.
    window.click(&format!("Open report {}", names[0]));
    window.fill("Report name", "As on screen");
    window.click("Deliver…");
    window.click("Web page to read or print…");
    let html = read("one.html");
    assert!(html.contains("As on screen") && !html.contains(names[1].as_str()));
    window.click("Deliver…");
    window.click("CSV file…");
    assert!(read("one.csv").contains("Consumer instruments"));
    window.click("Deliver…");
    window.click("CSV file…");
    assert!(window.has("Not exported"));
}

#[test]
fn the_overview_leads_to_the_report_behind_a_change() {
    let mut window = Window::sample();
    let name = full_name(&window, "Unallocated: up");
    window.click(&name);
    assert_eq!(window.app().page, Page::Reports);
    assert!(window.has("Not saved yet"));
    window.shot("flow-overview-question");
    // Looked at and left alone, it leaves nothing behind.
    window.click("All reports");
    assert!(!window.has("Not saved yet"));
    window.page("Overview");
    window.click("Open report Business units by month");
    assert!(window.has("Saved in this file"));
    assert!(window.has("Research, 2026-01: "));
    window.shot("flow-overview-trend");
    let shown = reports(&window);
    assert!(
        shown
            .iter()
            .any(|r| r.analysis.include == Include::Unallocated)
    );
}

#[test]
fn a_bar_is_clicked_and_broken_down() {
    // The first bar is below the legend.
    for (theme, size, name) in [
        (Theme::Dark, SIZE, "dark"),
        (Theme::Light, [1100.0, 700.0], "small"),
    ] {
        let mut window = Window::sample_at(size, theme, &[]);
        window.page("Reports");
        window.click("Open report What business units pay for, by applications");
        let chart = "Chart of What business units pay for, by applications";
        let rect = window.harness.get_by_label(chart).rect();
        let at = rect.left_top() + egui::vec2(rect.width() * 0.3, 40.0);
        window.harness.hover_at(at);
        window.settle();
        window.shot(&format!("{name}-report-pointer"));
        window.harness.drag_at(at);
        window.harness.drop_at(at);
        window.settle();
        assert!(window.has("Break down by Vendor"));
        assert!(window.has("Leave out Consumer instruments"));
        window.shot(&format!("{name}-report-menu"));
        window.click("Break down by Vendor");
        assert!(window.has("Change filter Business units: Consumer instruments"));
        window.shot(&format!("{name}-report-drilled"));
        window.harness.get_by_label("Total").scroll_to_me();
        window.settle();
        window.shot(&format!("{name}-report-scrolled"));
    }
}
