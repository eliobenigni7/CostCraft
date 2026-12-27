//! What surrounds every page: top bar, rail, messages, the trace and the prompts.

use costcraft_core::*;
use egui::accesskit::Role;
use egui::{
    Align, Button, CentralPanel, Frame, Layout, Margin, Panel, PopupCloseBehavior, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};

use crate::app::{Action, App, Cx, Page, Prompt, Session, Tone, Trouble};
use crate::files::Ask;
use crate::results::View;
use crate::theme::{self, palette};
use crate::widgets::{
    self, bold, choose, dialog, empty, field, focus_ring, grouped, percent, primary, weak,
};

pub fn show(app: &mut App, ui: &mut Ui, session: &Session, cx: &mut Cx, trouble: &Trouble) {
    let p = palette(ui);
    let bar = Frame::new()
        .fill(p.frame)
        .inner_margin(Margin::symmetric(12, 0));
    Panel::top("top")
        .exact_size(44.0)
        .resizable(false)
        .frame(bar)
        .show(ui, |ui| top_bar(app, ui, session, cx));
    if let Some(id) = &cx.view.scenario {
        let name = cx
            .doc
            .state()
            .scenarios
            .iter()
            .find(|s| s.id == *id)
            .map_or(id.clone(), |s| s.name.clone());
        scenario_banner(ui, cx, &name);
    }
    message(app, ui);
    Panel::left("rail")
        .exact_size(theme::RAIL)
        .resizable(false)
        .frame(Frame::new().fill(p.frame).inner_margin(Margin {
            left: 0,
            right: 0,
            top: 8,
            bottom: 8,
        }))
        .show(ui, |ui| rail(app, ui, cx));
    if app.trace.is_open() {
        Panel::right("trace")
            .default_size(theme::TRACE)
            .size_range(300.0..=620.0)
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(16, 14)),
            )
            .show(ui, |ui| app.trace.show(ui, cx));
    }
    CentralPanel::default()
        .frame(Frame::new().fill(p.surface).inner_margin(theme::PAGE))
        .show(ui, |ui| page(app, ui, cx, trouble));
}

fn page(app: &mut App, ui: &mut Ui, cx: &mut Cx, trouble: &Trouble) {
    let page = app.page;
    if let Some(problem) = &trouble.broken_scenario {
        empty(
            ui,
            "This scenario no longer fits the model",
            "The model changed in a way that one of the scenario's changes cannot follow. The \
             model is shown without it. Remove that change in Scenarios.",
        );
        ui.colored_label(palette(ui).error, problem);
        ui.add_space(12.0);
    }
    let (pages, import) = app.parts();
    if let Some(wizard) = import {
        if wizard.show(ui, cx) {
            *import = None;
        }
        return;
    }
    let needs_figures = matches!(
        page,
        Page::Overview | Page::Flow | Page::Results | Page::Reports | Page::Unallocated
    );
    if needs_figures && !figures_ready(ui, cx, trouble, page) {
        return;
    }
    // Reports wait for figures of their own.
    if needs_figures && !cx.fresh && page != Page::Reports {
        ui.multiply_opacity(0.45);
    }
    match page {
        Page::Overview => pages.overview.show(ui, cx),
        Page::Flow => pages.flow.show(ui, cx),
        Page::Results => pages.results.show(ui, cx),
        Page::Reports => pages.reports.show(ui, cx),
        Page::Compare => pages.compare.show(ui, cx),
        Page::Unallocated => pages.unallocated.show(ui, cx),
        Page::Ledger => pages.ledger.show(ui, cx),
        Page::Model => pages.model.show(ui, cx),
        Page::Rules => pages.rules.show(ui, cx),
        Page::Drivers => pages.drivers.show(ui, cx),
        Page::Scenarios => pages.scenarios.show(ui, cx),
        Page::Proposals => pages.proposals.show(ui, cx),
        Page::History => pages.history.show(ui, cx),
    }
}

/// Explains why there is nothing to show, and says so. True when there are figures.
fn figures_ready(ui: &mut Ui, cx: &mut Cx, trouble: &Trouble, page: Page) -> bool {
    if trouble.crashed {
        widgets::page_title(ui, page.name(), "");
        empty(
            ui,
            "The calculation stopped",
            "CostCraft met an internal error while calculating. The document is unchanged. \
             Undo the last change to see figures again.",
        );
        return false;
    }
    if let Some(failure) = &trouble.failure {
        widgets::page_title(ui, page.name(), "");
        let p = palette(ui);
        empty(
            ui,
            &format!("{} cannot be calculated", failure.period),
            "Nothing is shown rather than something wrong.",
        );
        ui.colored_label(p.error, failure.error.to_string());
        ui.add_space(8.0);
        match &failure.error {
            Error::MissingRate(_) => {
                if ui.button("Go to exchange rates").clicked() {
                    cx.act(Action::Rates);
                }
            }
            Error::Loop(_) if ui.button("Go to rules").clicked() => {
                cx.act(Action::Go(Page::Rules));
            }
            _ => {}
        }
        return false;
    }
    let Some(results) = cx.results else {
        ui.horizontal(|ui| {
            ui.spinner();
            weak(ui, "Calculating…");
        });
        return false;
    };
    if results.runs.iter().all(|r| r.batches.is_empty()) {
        widgets::page_title(ui, page.name(), "");
        empty(
            ui,
            "No ledger lines in this selection",
            "Import a ledger to see where its cost goes, or choose another version or period \
             in the top bar.",
        );
        if primary(ui, true, "Import a ledger").clicked() {
            cx.act(Action::Import(crate::import::Kind::Ledger));
        }
        return false;
    }
    true
}

// ---- top bar ---------------------------------------------------------------------------------

fn top_bar(app: &mut App, ui: &mut Ui, session: &Session, cx: &mut Cx) {
    let p = palette(ui);
    ui.horizontal_centered(|ui| {
        file_menu(app, ui, &mut cx.out);
        for (text, label, action) in [
            ("Undo", cx.doc.undo_label(), Action::Undo),
            ("Redo", cx.doc.redo_label(), Action::Redo),
        ] {
            let button = Button::new(text).frame_when_inactive(false);
            let response = ui.add_enabled(label.is_some(), button);
            if let Some(label) = label {
                let response = response.on_hover_text(format!("{text}: {label}"));
                if response.clicked() {
                    cx.act(action);
                }
            }
        }
        rule(ui);
        let room = (ui.available_width() - 640.0).clamp(80.0, 260.0);
        ui.allocate_ui_with_layout(
            vec2(room, 40.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_width(room);
                ui.spacing_mut().item_spacing.x = 6.0;
                let status = if app.saving {
                    "saving…"
                } else if session.path.is_none() {
                    "not saved"
                } else if session.is_dirty() {
                    "unsaved changes"
                } else {
                    "saved"
                };
                let hover = session.path.as_ref().map_or_else(
                    || "Not in a file yet".to_string(),
                    |p| p.display().to_string(),
                );
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(RichText::new(session.name()).font(theme::display(14.0)))
                            .truncate(),
                    )
                    .on_hover_text(hover);
                    ui.add(
                        egui::Label::new(RichText::new(status).font(theme::small()).color(p.weak))
                            .truncate(),
                    );
                });
            },
        );
        selectors(ui, cx);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            unallocated_gauge(ui, cx);
        });
    });
    let r = ui.max_rect();
    ui.painter().hline(
        r.x_range().expand(12.0),
        r.bottom(),
        Stroke::new(1.0, p.line),
    );
}

fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 22.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, palette(ui).line_strong),
    );
}

fn file_menu(app: &mut App, ui: &mut Ui, out: &mut Vec<Action>) {
    ui.menu_button("File", |ui| {
        ui.set_min_width(230.0);
        let mut item = |ui: &mut Ui, text: &str, keys: &str, action: Action| {
            let button = Button::new(text).shortcut_text(keys);
            if ui.add(button).accessible_name(text).clicked() {
                out.push(action);
            }
        };
        item(ui, "New…", "Ctrl+N", Action::New);
        item(ui, "New from template…", "", Action::Ask(Ask::OpenTemplate));
        item(ui, "Open…", "Ctrl+O", Action::Ask(Ask::Open));
        item(ui, "Sample model", "", Action::Sample);
        ui.separator();
        item(ui, "Save", "Ctrl+S", Action::Save);
        item(ui, "Save as…", "Ctrl+Shift+S", Action::Ask(Ask::SaveAs));
        ui.separator();
        item(ui, "Export to Excel…", "", Action::Ask(Ask::ExportXlsx));
        item(ui, "Export to CSV…", "", Action::Ask(Ask::ExportCsv));
        item(ui, "Save as template…", "", Action::Ask(Ask::SaveTemplate));
        if !app.preferences.recent.is_empty() {
            ui.separator();
            for path in &app.preferences.recent {
                let name = path
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                let response = ui
                    .add(Button::new(&name).truncate())
                    .on_hover_text(path.display().to_string());
                if response.clicked() {
                    out.push(Action::Open(path.clone()));
                }
            }
        }
        ui.separator();
        theme_choice(app, ui);
    });
}

pub fn theme_choice(app: &mut App, ui: &mut Ui) {
    use egui::ThemePreference::{Dark, Light, System};
    for (value, name) in [
        (System, "Follow the system's appearance"),
        (Light, "Light appearance"),
        (Dark, "Dark appearance"),
    ] {
        if ui.radio(app.preferences.theme == value, name).clicked() {
            let ctx = ui.ctx().clone();
            app.set_theme(&ctx, value);
        }
    }
}

fn selectors(ui: &mut Ui, cx: &mut Cx) {
    let state = cx.doc.state();
    let mut version = cx.view.version.clone();
    let versions: Vec<(Id, String)> = state
        .versions
        .iter()
        .map(|v| (v.id.clone(), v.name.clone()))
        .collect();
    if choose(ui, "Version", &mut version, &versions, 104.0) {
        let mut view = View {
            version,
            scenario: None,
            ..cx.view.clone()
        };
        view.repair(state);
        cx.act(Action::Look(view));
    }
    period_popup(ui, cx);
    let mut scenario = cx.view.scenario.clone();
    let mut scenarios = vec![(None, "No scenario".to_string())];
    scenarios.extend(
        cx.doc
            .state()
            .scenarios
            .iter()
            .filter(|s| s.version == cx.view.version)
            .map(|s| (Some(s.id.clone()), s.name.clone())),
    );
    if choose(ui, "Scenario", &mut scenario, &scenarios, 124.0) {
        cx.act(Action::Look(View {
            scenario,
            ..cx.view.clone()
        }));
    }
}

fn period_popup(ui: &mut Ui, cx: &mut Cx) {
    let state = cx.doc.state();
    let view = cx.view.clone();
    let closed = view.from == view.to && state.is_closed(&view.version, view.to);
    let mut text = view.period_label();
    if closed {
        text.push_str(" closed");
    }
    let button = ui
        .add(Button::new(&text).min_size(vec2(84.0, 0.0)))
        .accessible_name(format!("Period: {text}"));
    let months = state.periods(&view.version);
    egui::Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(330.0);
            ui.spacing_mut().button_padding.x = 7.0;
            if months.is_empty() {
                weak(ui, "This version has no ledger lines or metrics yet.");
                return;
            }
            let chips = |ui: &mut Ui, name: &str, on: &dyn Fn(Period) -> bool| {
                let mut picked = None;
                ui.push_id(name, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for month in &months {
                            let response = ui
                                .selectable_label(on(*month), month.to_string())
                                .accessible_name(format!("{name} {month}"));
                            if response.clicked() {
                                picked = Some(*month);
                            }
                        }
                    });
                });
                picked
            };
            ui.label(bold("One month"));
            let single = view.from == view.to;
            if let Some(month) = chips(ui, "Month", &|m| single && m == view.to) {
                cx.act(Action::Look(View {
                    from: month,
                    to: month,
                    ..view.clone()
                }));
                ui.close();
            }
            ui.add_space(6.0);
            ui.label(bold("Several months"));
            weak(ui, "From");
            if let Some(from) = chips(ui, "From", &|m| m == view.from) {
                cx.act(Action::Look(View {
                    from,
                    to: view.to.max(from),
                    ..view.clone()
                }));
            }
            weak(ui, "To");
            if let Some(to) = chips(ui, "To", &|m| m == view.to) {
                cx.act(Action::Look(View {
                    from: view.from.min(to),
                    to,
                    ..view.clone()
                }));
            }
            let start = state.model.settings.fiscal_year_start;
            let year = view.to.fiscal_year(start);
            let first = (0..12)
                .scan(view.to, |m, _| {
                    let now = *m;
                    *m = before(now);
                    Some(now)
                })
                .take_while(|m| m.fiscal_year(start) == year)
                .last()
                .unwrap_or(view.to);
            ui.add_space(4.0);
            if ui
                .button(format!("Fiscal year {year} to {}", view.to))
                .clicked()
            {
                cx.act(Action::Look(View {
                    from: first,
                    ..view.clone()
                }));
                ui.close();
            }
            ui.separator();
            let is_closed = state.is_closed(&view.version, view.to);
            let words = if is_closed {
                format!(
                    "{} is closed: it keeps its lines, metrics, rates and the model of that \
                         moment.",
                    view.to
                )
            } else {
                format!(
                    "{} is open: changes to the model, drivers and ledger affect it.",
                    view.to
                )
            };
            // A menu stretches what it holds, which would spread the words.
            ui.with_layout(Layout::top_down(Align::Min), |ui| weak(ui, words));
            let act = if is_closed { "Reopen" } else { "Close" };
            if ui.button(format!("{act} {}…", view.to)).clicked() {
                cx.act(Action::AskClosing(view.version.clone(), view.to));
                ui.close();
            }
        });
}

fn before(p: Period) -> Period {
    if p.month() == 1 {
        Period::new(p.year() - 1, 12)
    } else {
        Period::new(p.year(), p.month() - 1)
    }
    .unwrap_or(p)
}

/// The amount that stopped, always in sight, over a gauge of the whole ledger.
fn unallocated_gauge(ui: &mut Ui, cx: &mut Cx) {
    let p = palette(ui);
    let Some(results) = cx.results else { return };
    if results.runs.is_empty() {
        return;
    }
    let decimals = results.decimals();
    let amount = grouped(results.stopped_shown, decimals);
    let share = percent(results.stopped, results.total);
    let none = results.unallocated.is_empty();
    let (rect, response) = ui.allocate_exact_size(vec2(214.0, 36.0), Sense::click());
    let name = if none {
        "Everything is allocated".to_string()
    } else {
        format!("Unallocated cost {amount} {}, {share}", cx.currency())
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    let mut painter = ui.painter_at(rect);
    if !cx.fresh {
        painter.set_opacity(0.45);
    }
    if response.hovered() {
        painter.rect_filled(rect, 3.0, p.line);
    }
    let inner = rect.shrink2(vec2(6.0, 0.0));
    let y = rect.top() + 14.0;
    painter.text(
        pos2(inner.left(), y),
        egui::Align2::LEFT_CENTER,
        "Unallocated",
        theme::small(),
        p.weak,
    );
    painter.text(
        pos2(inner.right(), y),
        egui::Align2::RIGHT_CENTER,
        if none {
            "none".to_string()
        } else {
            format!("{amount}  {share}")
        },
        theme::strong(),
        if none { p.ink } else { p.stopped },
    );
    let gauge = Rect::from_min_max(
        pos2(inner.left(), rect.bottom() - 9.0),
        pos2(inner.right(), rect.bottom() - 5.0),
    );
    painter.rect_filled(gauge, 0.0, p.band);
    if !none {
        let mut width = gauge.width() * widgets::ratio(results.stopped, results.total);
        width = width.max(2.0);
        let stop = Rect::from_min_max(pos2(gauge.right() - width, gauge.top()), gauge.max);
        painter.rect_filled(stop, 0.0, p.stopped);
    }
    focus_ring(ui, &response);
    if response
        .on_hover_text(format!(
            "{share} of the ledger total of {} {} stopped before the last tier{}",
            grouped(results.total, decimals),
            cx.currency(),
            super::overview::without_last_tier(results)
        ))
        .clicked()
    {
        cx.act(Action::Go(Page::Unallocated));
    }
}

// ---- rail, banner, messages ------------------------------------------------------------------

fn rail(app: &mut App, ui: &mut Ui, cx: &mut Cx) {
    let p = palette(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, group) in Page::GROUPS.iter().enumerate() {
        if i > 0 {
            ui.add_space(8.0);
            let y = ui.cursor().top();
            ui.painter().hline(
                ui.max_rect().x_range().shrink(16.0),
                y,
                Stroke::new(1.0, p.line),
            );
            ui.add_space(9.0);
        }
        for page in *group {
            let on = app.page == *page;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, page.name()));
            if on {
                ui.painter().rect_filled(rect, 0.0, p.surface);
                let mark = Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
                ui.painter().rect_filled(mark, 0.0, p.accent);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, 0.0, p.line);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(2.0),
                    2.0,
                    Stroke::new(2.0, p.accent),
                    egui::StrokeKind::Inside,
                );
            }
            ui.painter().text(
                pos2(rect.left() + 18.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                page.name(),
                theme::display(14.0),
                if on { p.ink } else { p.weak },
            );
            if response.clicked() {
                cx.act(Action::Go(*page));
            }
        }
    }
}

fn scenario_banner(ui: &mut Ui, cx: &mut Cx, name: &str) {
    let p = palette(ui);
    Panel::top("scenario")
        .exact_size(32.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(p.accent)
                .inner_margin(Margin::symmetric(18, 0)),
        )
        .show(ui, |ui| {
            let leave = View {
                scenario: None,
                ..cx.view.clone()
            };
            ui.horizontal_centered(|ui| {
                ui.label(
                    RichText::new(format!("Scenario: {name}"))
                        .font(theme::strong())
                        .color(p.on_accent),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut quiet = |ui: &mut Ui, text: &str, action: Action| {
                        let button = Button::new(RichText::new(text).color(p.on_accent))
                            .fill(p.accent)
                            .stroke(Stroke::new(1.0, p.on_accent));
                        let response = ui.add(button);
                        if response.has_focus() {
                            ui.painter().rect_stroke(
                                response.rect,
                                3.0,
                                Stroke::new(3.0, p.on_accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.clicked() {
                            cx.act(action);
                        }
                    };
                    quiet(ui, "Leave scenario", Action::Look(leave));
                    quiet(ui, "Its changes", Action::Go(Page::Scenarios));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "What you change in the model, rules and drivers goes into \
                                     this scenario only.",
                                )
                                .color(p.on_accent),
                            )
                            .truncate(),
                        );
                    });
                });
            });
        });
}

fn message(app: &mut App, ui: &mut Ui) {
    let p = palette(ui);
    let Some(message) = &app.message else { return };
    let mut close = false;
    let problem = message.tone == Tone::Problem;
    Panel::top("message")
        .resizable(false)
        .frame(
            Frame::new()
                .fill(p.raised)
                .inner_margin(Margin::symmetric(18, 8)),
        )
        .show(ui, |ui| {
            let mark = Rect::from_min_max(
                pos2(ui.max_rect().left() - 18.0, ui.max_rect().top() - 8.0),
                pos2(ui.max_rect().left() - 14.0, ui.max_rect().bottom() + 8.0),
            );
            let color = if problem { p.error } else { p.accent };
            ui.horizontal_top(|ui| {
                ui.label(bold(&message.title).color(color));
                let room = ui.available_width() - 80.0;
                ui.allocate_ui_with_layout(vec2(room, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(room);
                    ScrollArea::vertical()
                        .max_height(110.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for line in &message.lines {
                                ui.add(egui::Label::new(line).wrap().selectable(true));
                            }
                        });
                });
                close = ui.button("Dismiss").clicked();
            });
            ui.painter()
                .with_clip_rect(mark)
                .rect_filled(mark, 0.0, color);
        });
    if close {
        app.message = None;
    }
}

// ---- prompts ---------------------------------------------------------------------------------

/// What an answer does to the window.
type Answer = Box<dyn FnOnce(&mut App)>;

pub fn prompts(app: &mut App, ui: &mut Ui, out: &mut Vec<Action>) {
    let Some(mut prompt) = app.prompt.take() else {
        return;
    };
    let ctx = ui.ctx().clone();
    let mut keep = true;
    let mut then: Option<Answer> = None;
    let response = dialog(ui, "prompt").show(&ctx, |ui| {
        ui.set_width(460.0);
        let title = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).font(theme::display(18.0)));
            ui.add_space(2.0);
        };
        match &mut prompt {
            Prompt::Unsaved(after) => {
                title(ui, "Save your changes first?");
                weak(
                    ui,
                    "Changes since the last save will be lost if you discard them.",
                );
                if app.pending() > 0 {
                    weak(
                        ui,
                        "Some edits are typed but not applied. They are lost either way: cancel, \
                         then apply them in Rules or Model, or save the report, to keep them.",
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if primary(ui, true, "Save").clicked() {
                        let (after, ctx) = (after.clone(), ctx.clone());
                        then = Some(Box::new(move |app| app.save(&ctx, after)));
                        keep = false;
                    }
                    if ui.button("Discard").clicked() {
                        let (after, ctx) = (after.clone(), ctx.clone());
                        then = Some(Box::new(move |app| app.proceed(&ctx, after)));
                        keep = false;
                    }
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            }
            Prompt::NewDocument { name, currency } => {
                title(ui, "New cost model");
                weak(
                    ui,
                    "It starts with four tiers, the dimensions most ledgers can fill and a few \
                     metrics. All of it can be changed.",
                );
                ui.add_space(6.0);
                field(ui, "Name", name, 300.0);
                field(ui, "Reporting currency", currency, 70.0)
                    .on_hover_text("A three-letter code, such as EUR");
                *currency = currency.to_uppercase();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let ready = !name.trim().is_empty() && currency.len() == 3;
                    if primary(ui, ready, "Create").clicked() {
                        let model = starter_model(name.trim(), currency);
                        then = Some(Box::new(move |app| {
                            let problems = model.problems();
                            if problems.is_empty() {
                                app.start(Document::new(model), None, None);
                            } else {
                                app.problem("Not created", &problems.join("\n"));
                            }
                        }));
                        keep = false;
                    }
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            }
            Prompt::ChangedOnDisk => {
                title(ui, "The file on disk is another one");
                weak(
                    ui,
                    "Someone, or another window, changed it since you opened it. Saving over it \
                     would lose those changes. Save yours as a copy, then compare the two files.",
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if primary(ui, true, "Save as a copy…").clicked() {
                        let ctx = ctx.clone();
                        then = Some(Box::new(move |app| app.save_as(&ctx)));
                        keep = false;
                    }
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            }
            Prompt::Closing { version, period } => {
                let closed = app
                    .session
                    .as_ref()
                    .is_some_and(|s| s.doc.state().is_closed(version, *period));
                if closed {
                    title(ui, &format!("Reopen {version} {period}?"));
                    weak(
                        ui,
                        "It will run through today's model again, so its figures may change. The \
                         model kept at closing is dropped. The journal records who reopened it.",
                    );
                } else {
                    title(ui, &format!("Close {version} {period}?"));
                    weak(
                        ui,
                        "Its ledger lines, metrics and rates can no longer change, and it always \
                         runs through the model as it is now, whatever happens to the model \
                         later. You can reopen it.",
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let act = if closed { "Reopen" } else { "Close" };
                    if primary(ui, true, &format!("{act} period")).clicked() {
                        let (version, period) = (version.clone(), *period);
                        out.push(Action::ApplyToDocument(vec![if closed {
                            Command::ReopenPeriod { version, period }
                        } else {
                            Command::ClosePeriod { version, period }
                        }]));
                        keep = false;
                    }
                    if ui.button("Cancel").clicked() {
                        keep = false;
                    }
                });
            }
            Prompt::Leftovers(list) => {
                title(ui, "Unsaved work was found");
                weak(
                    ui,
                    "CostCraft did not close properly. Restore opens the copy it kept; discard \
                     deletes that copy.",
                );
                ui.add_space(6.0);
                let mut gone = None;
                for (i, item) in list.iter().enumerate() {
                    let name = item
                        .original
                        .as_ref()
                        .map_or_else(|| "Never saved".to_string(), |p| p.display().to_string());
                    ui.horizontal(|ui| {
                        if ui
                            .button("Restore")
                            .accessible_name(format!("Restore {name}"))
                            .clicked()
                        {
                            let (item, ctx) = (item.clone(), ctx.clone());
                            then = Some(Box::new(move |app| {
                                app.open_file(&ctx, item.copy, Some(item.original));
                            }));
                            gone = Some(i);
                        }
                        if ui
                            .button("Discard")
                            .accessible_name(format!("Discard {name}"))
                            .clicked()
                        {
                            crate::files::remove_copy(&item.copy);
                            gone = Some(i);
                        }
                        ui.add(egui::Label::new(&name).truncate());
                    });
                }
                if let Some(i) = gone {
                    list.remove(i);
                }
                ui.add_space(6.0);
                if ui.button("Decide later").clicked() {
                    keep = false;
                }
                keep &= !list.is_empty() && then.is_none();
            }
            Prompt::Template(dropped, values) => {
                title(ui, "Template saved");
                ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if dropped.is_empty() {
                        weak(ui, "Nothing had to be left out.");
                    } else {
                        ui.label(bold("Left out, because it belongs to this client"));
                        for line in dropped.iter() {
                            ui.label(line);
                        }
                    }
                    if !values.is_empty() {
                        ui.add_space(8.0);
                        ui.label(bold("Still written in its rules"));
                        weak(
                            ui,
                            "A vendor or a site is client data too. Check each of these before \
                             the template leaves this client.",
                        );
                        for line in values.iter() {
                            ui.label(line);
                        }
                    }
                });
                ui.add_space(10.0);
                if primary(ui, true, "Done").clicked() {
                    keep = false;
                }
            }
        }
    });
    // Leftovers wait for a decision; everything else can be dismissed.
    if response.should_close() && !matches!(prompt, Prompt::Leftovers(_)) {
        keep = false;
    }
    if keep && app.prompt.is_none() {
        app.prompt = Some(prompt);
    }
    if let Some(then) = then {
        then(app);
    }
}
