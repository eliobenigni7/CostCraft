//! What the window shows when no document is open.

use egui::{CentralPanel, Frame, RichText, Ui, vec2};

use crate::app::{Action, App, Tone};
use crate::files::Ask;
use crate::theme::{self, palette};
use crate::widgets::{link, primary, weak};

pub fn show(app: &mut App, ui: &mut Ui) -> Vec<Action> {
    let p = palette(ui);
    let mut out = vec![];
    CentralPanel::default()
        .frame(Frame::new().fill(p.surface))
        .show(ui, |ui| {
            let all = ui.max_rect();
            let width = 620.0;
            let left = ((all.width() - width) / 2.0).max(24.0);
            let top = (all.height() * 0.2).max(24.0);
            let area = egui::Rect::from_min_size(
                all.min + vec2(left, top),
                vec2(width.min(all.width() - 48.0), all.height() - top),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                start(app, ui, &mut out);
            });
        });
    out
}

fn start(app: &mut App, ui: &mut Ui, out: &mut Vec<Action>) {
    let p = palette(ui);
    ui.label(RichText::new("CostCraft").font(theme::display(34.0)));
    ui.label(
        RichText::new("Follow every unit of technology spend, from the ledger to who uses it.")
            .size(15.0)
            .color(p.weak),
    );
    ui.add_space(20.0);
    ledger_ruler(ui);
    ui.add_space(24.0);
    if app.opening {
        ui.horizontal(|ui| {
            ui.spinner();
            weak(ui, "Opening…");
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = vec2(16.0, 7.0);
        if primary(ui, true, "Explore the sample").clicked() {
            out.push(Action::Sample);
        }
        if ui.button("New…").clicked() {
            out.push(Action::New);
        }
        if ui.button("New from template…").clicked() {
            out.push(Action::Ask(Ask::OpenTemplate));
        }
        if ui.button("Open…").clicked() {
            out.push(Action::Ask(Ask::Open));
        }
    });
    if let Some(message) = &app.message {
        ui.add_space(14.0);
        let color = if message.tone == Tone::Problem {
            p.error
        } else {
            p.ink
        };
        ui.colored_label(
            color,
            format!("{}: {}", message.title, message.lines.join("\n")),
        );
    }
    if !app.preferences.recent.is_empty() {
        ui.add_space(24.0);
        ui.label(RichText::new("Recent files").font(theme::display(15.0)));
        for path in app.preferences.recent.clone() {
            ui.horizontal(|ui| {
                let name = path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                if link(ui, &name, "").clicked() {
                    out.push(Action::Open(path.clone()));
                }
                let folder = path
                    .parent()
                    .map_or(String::new(), |f| f.display().to_string());
                ui.add(egui::Label::new(RichText::new(folder).color(p.weak)).truncate());
            });
        }
    }
    ui.add_space(24.0);
    weak(
        ui,
        "Everything stays on this computer. CostCraft never connects to a network.",
    );
}

/// The idea of the tool in one mark: the ledger keeps its length through every tier, and what
/// stops on the way is in its own colour.
fn ledger_ruler(ui: &mut Ui) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), egui::Sense::hover());
    let painter = ui.painter();
    for (i, stopped) in [0.0, 0.04, 0.07, 0.12].into_iter().enumerate() {
        let y = rect.top() + i as f32 * 17.0;
        let cut = rect.right() - rect.width() * stopped;
        let bar = |from: f32, to: f32| {
            egui::Rect::from_min_max(egui::pos2(from, y), egui::pos2(to, y + 11.0))
        };
        let gap = if stopped > 0.0 { 2.0 } else { 0.0 };
        painter.rect_filled(bar(rect.left(), cut - gap), 0.0, p.accent);
        painter.rect_filled(bar(cut, rect.right()), 0.0, p.stopped);
    }
}
