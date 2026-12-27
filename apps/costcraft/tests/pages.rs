//! Every page on the sample, in both themes and at both sizes.

mod common;

use common::{Window, window};
use egui::Theme;
use egui_kittest::kittest::Queryable as _;

const PAGES: [&str; 13] = [
    "Overview",
    "Flow",
    "Results",
    "Reports",
    "Compare",
    "Unallocated",
    "Ledger",
    "Model",
    "Rules",
    "Drivers",
    "Scenarios",
    "Proposals",
    "History",
];

fn visit(name: &str, size: [f32; 2], theme: Theme) {
    window(size, theme, &[]).shot(&format!("{name}-start"));
    let mut window = Window::sample_at(size, theme, &[]);
    for (i, page) in PAGES.iter().enumerate() {
        window.page(page);
        assert!(window.app().message.is_none(), "{page} complains");
        for node in window
            .harness
            .get_all_by_role(egui::accesskit::Role::Button)
        {
            let inside = node.rect().right() <= size[0];
            assert!(inside, "{page}: off the window: {node:?}");
        }
        window.shot(&format!("{name}-{:02}-{}", i + 1, page.to_lowercase()));
        if *page == "Reports" {
            window.click("Open report Business units by month");
            window.shot(&format!("{name}-report"));
            window.click("All reports");
        }
    }
}

#[test]
fn every_page_in_the_light() {
    visit("light", [1440.0, 900.0], Theme::Light);
}

#[test]
fn every_page_in_the_dark() {
    visit("dark", [1440.0, 900.0], Theme::Dark);
}

#[test]
fn every_page_in_a_small_window() {
    visit("small", [1100.0, 700.0], Theme::Light);
}
