//! Who changed what, newest first.

use costcraft_core::JournalEntry;
use egui::Ui;

use crate::app::Cx;
use crate::widgets::{Table, col, empty, page_title, search, wide};

#[derive(Default)]
pub struct History {
    filter: String,
}

impl History {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(
            ui,
            "History",
            "Every change to this file. An undo is a change too, so nothing disappears from here.",
        );
        let journal = cx.doc.journal();
        if journal.is_empty() {
            empty(
                ui,
                "No changes yet",
                "What you do from now on is listed here.",
            );
            return;
        }
        search(ui, "Filter by change or author", &mut self.filter, 260.0);
        ui.add_space(4.0);
        let wanted = self.filter.to_lowercase();
        // ponytail: scans the journal while a filter is typed; index it if it grows past 100k.
        let shown: Vec<&JournalEntry> = journal
            .iter()
            .rev()
            .filter(|e| {
                wanted.is_empty()
                    || e.author.to_lowercase().contains(&wanted)
                    || e.changes.iter().any(|c| c.to_lowercase().contains(&wanted))
            })
            .collect();
        Table::new(
            "journal",
            vec![
                col("Revision", 70.0),
                col("When (UTC)", 150.0),
                col("Who", 220.0),
                wide("What", 320.0),
            ],
        )
        .show(ui, shown.len(), |row, i| {
            let entry = shown[i];
            row.weak(entry.revision.to_string());
            row.text(entry.at.replace('T', " ").trim_end_matches('Z'));
            row.text(&entry.author).on_hover_text(&entry.author);
            let text = match entry.changes.as_slice() {
                [] => String::new(),
                [one] => one.clone(),
                [first, rest @ ..] => format!("{first} and {} more", rest.len()),
            };
            let list = entry.changes.iter().take(20).cloned().collect::<Vec<_>>();
            row.text(text).on_hover_text(list.join("\n"));
        });
    }
}
