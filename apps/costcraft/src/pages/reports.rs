//! Questions about the cost of a tier, kept in the file: a board of them, and one at a time to
//! change it and to follow a figure down to its ledger lines.

use std::collections::{BTreeMap, BTreeSet};

use costcraft_core::*;
use egui::{
    Button, Checkbox, Frame, Popup, Rect, Response, RichText, ScrollArea, Sense, Stroke, TextEdit,
    Ui, vec2,
};

use crate::app::{Action, Cx};
use crate::editors::{Draft, Drafts, new_id};
use crate::files::{Ask, Format};
use crate::jobs::Memo;
use crate::results::{Stage, View, refs};
use crate::sheet::{self, Sheet, above, figure_words};
use crate::theme::{self, palette};
use crate::trace::Behind;
use crate::widgets::{act, bold, choose, dialog, empty, fade, page_title, primary, search, weak};

/// Rows of the short table on a card.
const SHORT: usize = 8;

#[derive(Default)]
pub struct Reports {
    drafts: Drafts<Report>,
    /// New reports as they began: one that nobody touched is not worth a question on closing.
    begun: BTreeMap<Id, Report>,
    open: Option<Open>,
    cards: BTreeMap<Id, Sheet>,
    /// How tall each card was, so that neighbours can be equally tall.
    heights: BTreeMap<Id, f32>,
}

type Options = Vec<(Axis, String)>;

/// The report being worked on.
#[derive(Default)]
struct Open {
    id: Id,
    sheet: Sheet,
    /// How it was before each step down, and which rows were folded.
    trail: Vec<(Report, BTreeSet<Vec<Key>>)>,
    folded: BTreeSet<Vec<Key>>,
    picker: Option<Picker>,
    /// The figure of the chart that was clicked, by row and column.
    spot: Option<(Option<usize>, Option<usize>)>,
    options: Memo<(Stage, View, Id), Options>,
    filters: Memo<(Stage, View, Analysis), Vec<String>>,
}

/// Members being chosen for a filter.
struct Picker {
    axis: Axis,
    name: String,
    /// The filter it replaces.
    at: Option<usize>,
    keys: BTreeSet<Key>,
    except: bool,
    search: String,
    sheet: Sheet,
}

/// What stands beside the rows.
#[derive(Clone, PartialEq)]
enum Side {
    Nothing,
    Columns(Axis),
    Against(Against),
}

/// What to do with a figure.
enum Drill {
    BreakDown(Axis),
    Only,
    LeaveOut(usize),
    ShowAll,
    Lines,
}

/// A figure by the members it belongs to.
struct Spot {
    at: Vec<(Axis, Key, String)>,
    shown: Decimal,
    /// On the side that the report compares with.
    before: bool,
}

enum Step {
    Stay,
    Leave,
    Save,
    SaveAsNew,
    Discard,
    Remove,
}

struct Card {
    report: Report,
    saved: bool,
    edited: bool,
}

impl Reports {
    /// Edits that are in no saved report.
    pub fn pending(&self) -> usize {
        self.drafts
            .edited()
            .filter(|(id, now)| self.begun.get(*id) != Some(now))
            .count()
    }

    /// Opens the saved report that asks this, or a new one.
    pub fn question(&mut self, state: &State, report: Report) {
        self.leave();
        let same = |r: &&Report| r.analysis == report.analysis && r.against == report.against;
        let known = state.reports.iter().find(same).map(|r| r.id.clone());
        let id = known.unwrap_or_else(|| self.begin(state, report));
        self.enter(id);
    }

    fn begin(&mut self, state: &State, mut report: Report) -> Id {
        report.id = new_id("New report", |id| {
            self.drafts.is_dirty(id) || state.reports.iter().any(|r| r.id == id)
        });
        let id = report.id.clone();
        self.begun.insert(id.clone(), report.clone());
        self.drafts.add(id.clone(), report);
        id
    }

    fn enter(&mut self, id: Id) {
        self.open = Some(Open {
            sheet: self.cards.remove(&id).unwrap_or_default(),
            id,
            ..Open::default()
        });
    }

    /// Back to the board. A new report that was only looked at is not kept.
    fn leave(&mut self) {
        let Some(open) = self.open.take() else { return };
        let untouched = self
            .drafts
            .edited()
            .any(|(id, now)| *id == open.id && self.begun.get(id) == Some(now));
        if untouched {
            self.drafts.discard(&open.id);
        } else {
            self.cards.insert(open.id, open.sheet);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let doc = cx.doc;
        if let Some(mut open) = self.open.take() {
            let current = doc.state().reports.iter().find(|r| r.id == open.id);
            if let Some(draft) = self.drafts.open(&open.id, current) {
                let step = open.show(ui, cx, draft);
                let now = draft.now.clone();
                self.open = Some(open);
                self.take(cx, step, now);
                return;
            }
            // Its creation was undone, or it was removed.
        }
        self.board(ui, cx);
    }

    fn take(&mut self, cx: &mut Cx, step: Step, mut now: Report) {
        let state = cx.doc.state();
        let id = now.id.clone();
        if now.name.trim().is_empty() {
            now.name = title(&now, state);
        }
        now.name = now.name.trim().to_string();
        let saved = state.reports.iter().find(|r| r.id == id);
        let put = |report: Report| {
            Action::ApplyToDocument(vec![Command::PutReport {
                report,
                position: None,
            }])
        };
        match step {
            Step::Stay => {}
            Step::Leave => self.leave(),
            Step::Save if saved.is_some() => {
                self.drafts.add(id, now.clone());
                cx.act(put(now));
            }
            Step::Save | Step::SaveAsNew => {
                if saved.is_some_and(|s| s.name == now.name) {
                    now.name.push_str(" (copy)");
                }
                now.id = new_id(&now.name, |id| state.reports.iter().any(|r| r.id == id));
                self.drafts.discard(&id);
                // Stays here, unsaved, if the document refuses it.
                self.drafts.add(now.id.clone(), now.clone());
                if let Some(open) = &mut self.open {
                    open.id = now.id.clone();
                }
                cx.act(put(now));
            }
            Step::Discard => {
                self.drafts.discard(&id);
                if let Some(open) = &mut self.open {
                    open.trail.clear();
                }
                if saved.is_none() {
                    self.open = None;
                }
            }
            Step::Remove => {
                self.drafts.discard(&id);
                self.open = None;
                if saved.is_some() {
                    cx.act(remove(id));
                }
            }
        }
    }

    // ---- the board ---------------------------------------------------------------------------

    fn board(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = cx.doc.state();
        page_title(
            ui,
            "Reports",
            &format!(
                "{}, in {}. Each report is read for what the top bar selects.",
                cx.view.period_label(),
                cx.currency()
            ),
        );
        let mut cards: Vec<Card> = state
            .reports
            .iter()
            .map(|r| Card {
                report: r.clone(),
                saved: true,
                edited: self.drafts.is_dirty(&r.id),
            })
            .collect();
        cards.extend(self.drafts.new_items().map(|r| Card {
            report: r.clone(),
            saved: false,
            edited: false,
        }));
        let mut start = false;
        if cards.is_empty() {
            empty(
                ui,
                "No reports yet",
                "A report is a question about cost, such as what each business unit costs by \
                 vendor: it is kept in this file and answered again for every month you look at.",
            );
            ui.horizontal(|ui| {
                if primary(ui, true, "Add the standard reports").clicked() {
                    let put = |report| Command::PutReport {
                        report,
                        position: None,
                    };
                    let reports = standard_reports(state).into_iter().map(put).collect();
                    cx.act(Action::ApplyToDocument(reports));
                }
                start = ui.button("New report").clicked();
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                start = primary(ui, true, "New report").clicked();
                deliver(ui, cx, &state.reports);
            });
            ui.add_space(8.0);
            self.cards(ui, cx, &cards);
        }
        if start {
            let tier = state.model.tiers.last().map_or("", |t| &t.id);
            let id = self.begin(state, asking(Analysis::new(tier, vec![Axis::Object])));
            self.enter(id);
        }
    }

    fn cards(&mut self, ui: &mut Ui, cx: &mut Cx, cards: &[Card]) {
        let across = if ui.available_width() >= 860.0 { 2 } else { 1 };
        // One at a time, from the top: each may take the whole memory it is allowed.
        let mut waiting = false;
        let mut open = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for (i, line) in cards.chunks(across).enumerate() {
                    let tall = line
                        .iter()
                        .filter_map(|c| self.heights.get(&c.report.id))
                        .fold(0.0, |a: f32, b| a.max(*b));
                    ui.columns(across, |columns| {
                        for (j, (ui, card)) in columns.iter_mut().zip(line).enumerate() {
                            ui.spacing_mut().item_spacing.x = theme::GAP;
                            let place = (i * across + j, cards.iter().filter(|c| c.saved).count());
                            ui.push_id(&card.report.id, |ui| {
                                if self.card(ui, cx, card, tall, place, &mut waiting) {
                                    open = Some(card.report.id.clone());
                                }
                            });
                        }
                    });
                    ui.add_space(10.0);
                }
            });
        if let Some(id) = open {
            self.enter(id);
        }
    }

    /// True when it was opened. `place` is its position and how many there are.
    fn card(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx,
        card: &Card,
        tall: f32,
        place: (usize, usize),
        waiting: &mut bool,
    ) -> bool {
        const MARGIN: f32 = 14.0;
        let p = palette(ui);
        let report = &card.report;
        let name = match report.name.trim() {
            "" => title(report, cx.doc.state()),
            name => name.to_string(),
        };
        let size = vec2(ui.available_width(), tall + 2.0 * MARGIN);
        let whole = Rect::from_min_size(ui.cursor().min, size);
        // The name is what the keyboard opens it with.
        let back = ui.interact(whole, ui.scope_id().with("card"), Sense::CLICK);
        let mut open = back.clicked();
        let edge = if back.hovered() { p.accent } else { p.line };
        let sheet = self.cards.entry(report.id.clone()).or_default();
        let frame = Frame::new()
            .stroke(Stroke::new(1.0, edge))
            .corner_radius(4.0)
            .inner_margin(MARGIN);
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let top = ui.cursor().top();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.set_max_height(theme::ROW);
                if card.saved {
                    more(ui, cx, report, &name, place, &mut open);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    let text = RichText::new(&name).font(theme::display(15.0));
                    open |= act(ui, text, &format!("Open report {name}")).clicked();
                });
            });
            if !report.note.is_empty() {
                weak(ui, &report.note);
            }
            if !card.saved {
                weak(ui, "Not saved yet");
            } else if card.edited {
                weak(
                    ui,
                    "It has edits that are not saved. This is the saved one.",
                );
            }
            if !*waiting {
                *waiting = !sheet.ask(ui, cx, cx.view, report);
            }
            if let Some(problem) = sheet.trouble() {
                ui.add_space(6.0);
                ui.label(bold("This report cannot be read"));
                ui.colored_label(p.error, problem);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    open |= ui
                        .button("Edit")
                        .accessible_name(format!("Edit report {name}"))
                        .clicked();
                    if card.saved
                        && ui
                            .button("Remove")
                            .accessible_name(format!("Remove report {name}"))
                            .clicked()
                    {
                        cx.act(remove(report.id.clone()));
                    }
                });
            } else if let Some(answer) = sheet.answer(report) {
                fade(ui, ui.scope_id().with("fade"), !sheet.is_current());
                sheet::notes(ui, &answer);
                for filter in &answer.filters {
                    weak(ui, filter);
                }
                ui.add_space(6.0);
                if sheet.chart(ui, report, Sense::hover()).is_none() {
                    let height = SHORT as f32 * theme::ROW;
                    sheet.table(ui, report, SHORT, height, &mut BTreeSet::new(), None);
                }
            } else {
                waiting_line(ui);
                ui.add_space(180.0);
            }
            let height = ui.min_rect().bottom() - top;
            self.heights.insert(report.id.clone(), height);
            ui.add_space((tall - height).max(0.0));
        });
        open
    }
}

fn waiting_line(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        weak(ui, "Calculating…");
    });
}

/// A report without a name yet.
pub fn asking(analysis: Analysis) -> Report {
    Report {
        id: String::new(),
        name: String::new(),
        note: String::new(),
        analysis,
        against: None,
        chart: Chart::Auto,
        show: Show::Amounts,
    }
}

fn remove(id: Id) -> Action {
    Action::ApplyToDocument(vec![Command::RemoveReport { id }])
}

/// Its place on the board, and removal.
fn more(
    ui: &mut Ui,
    cx: &mut Cx,
    report: &Report,
    name: &str,
    (at, count): (usize, usize),
    open: &mut bool,
) {
    let menu = ui.menu_button("More", |ui| {
        if ui.button("Open").clicked() {
            *open = true;
            ui.close();
        }
        for (text, to, can) in [
            ("Move earlier", at.saturating_sub(1), at > 0),
            ("Move later", at + 1, at + 1 < count),
        ] {
            if ui.add_enabled(can, Button::new(text)).clicked() {
                cx.act(Action::ApplyToDocument(vec![Command::PutReport {
                    report: report.clone(),
                    position: Some(to),
                }]));
                ui.close();
            }
        }
        if ui.button("Remove").clicked() {
            cx.act(remove(report.id.clone()));
            ui.close();
        }
    });
    menu.response.accessible_name(format!("More for {name}"));
}

fn deliver(ui: &mut Ui, cx: &mut Cx, reports: &[Report]) {
    ui.add_enabled_ui(!reports.is_empty(), |ui| {
        ui.menu_button("Deliver…", |ui| {
            let mut item = |ui: &mut Ui, text: &str, format: Format| {
                if ui.button(text).clicked() {
                    cx.act(Action::Ask(Ask::Deliver(format, reports.to_vec())));
                    ui.close();
                }
            };
            item(ui, "Web page to read or print…", Format::Html);
            item(ui, "Excel workbook…", Format::Xlsx);
            if reports.len() == 1 {
                item(ui, "CSV file…", Format::Csv);
            }
        });
    });
}

/// In the middle of a sentence. A name with other capitals, such as `IT towers`, stays.
fn lower(name: &str) -> String {
    let mut letters = name.chars();
    match letters.next() {
        Some(first) if !name.chars().skip(1).any(char::is_uppercase) => {
            first.to_lowercase().chain(letters).collect()
        }
        _ => name.into(),
    }
}

/// What a report is called until it has a name: `Business units by vendor, by month`.
fn title(report: &Report, state: &State) -> String {
    let a = &report.analysis;
    let name = |axis: &Axis| axis.name(&state.model, &a.tier);
    let mut out = a.rows.first().map_or(String::new(), name);
    if *a.rows.first().unwrap_or(&Axis::Object) != Axis::Object {
        let tier = Axis::Object.name(&state.model, &a.tier);
        out = format!("{tier} by {}", lower(&out));
    }
    for axis in a.rows.iter().skip(1).chain(&a.columns) {
        out.push_str(&format!(" by {}", lower(&name(axis))));
    }
    if let Some(against) = &report.against {
        out.push_str(&format!(" {}", against_words(state, against)));
    }
    out
}

/// Such a comparison cannot also break down or filter by time.
fn other_months(against: &Against) -> bool {
    !matches!(against, Against::Version(_))
}

fn against_words(state: &State, against: &Against) -> String {
    match against {
        Against::Version(id) => {
            let version = state.versions.iter().find(|v| v.id == *id);
            format!("against {}", version.map_or(id, |v| &v.name))
        }
        Against::PreviousPeriods => "against the months before".into(),
        Against::PreviousYear => "against the same months a year before".into(),
    }
}

// ---- one report ------------------------------------------------------------------------------

impl Open {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx, draft: &mut Draft<Report>) -> Step {
        let step = self.header(ui, cx, draft);
        let now = &mut draft.now;
        ui.add_space(4.0);
        self.sentence(ui, cx, now);
        self.pick(ui, cx, now);
        ui.add_space(2.0);
        let y = ui.cursor().top();
        let line = Stroke::new(1.0, palette(ui).line);
        ui.painter().hline(ui.max_rect().x_range(), y, line);
        ui.add_space(8.0);
        self.body(ui, cx, now);
        step
    }

    fn header(&mut self, ui: &mut Ui, cx: &mut Cx, draft: &mut Draft<Report>) -> Step {
        let mut step = Step::Stay;
        let (dirty, new) = (draft.is_dirty(), draft.loaded.is_none());
        ui.horizontal_wrapped(|ui| {
            if ui.button("All reports").clicked() {
                step = Step::Leave;
            }
            ui.add_space(8.0);
            if primary(ui, dirty, "Save report").clicked() {
                step = Step::Save;
            }
            if !new && ui.button("Save as new").clicked() {
                step = Step::SaveAsNew;
            }
            let discard = if new { "Discard" } else { "Discard changes" };
            if dirty && ui.button(discard).clicked() {
                step = Step::Discard;
            }
            let mut one = draft.now.clone();
            if one.name.trim().is_empty() {
                one.name = title(&one, cx.doc.state());
            }
            deliver(ui, cx, &[one]);
            if !new && ui.button("Remove").clicked() {
                step = Step::Remove;
            }
            ui.add_space(8.0);
            let status = match (new, dirty) {
                (true, _) => "Not saved yet",
                (_, true) => "Edited: the saved report stays as it was until you save",
                _ => "Saved in this file",
            };
            ui.label(RichText::new(status).color(palette(ui).weak));
        });
        let now = &mut draft.now;
        ui.horizontal(|ui| {
            let hint = title(now, cx.doc.state());
            let wide = (ui.available_width() * 0.42).min(460.0);
            let field = |text, hint: &str| {
                TextEdit::singleline(text)
                    .hint_text(hint.to_string())
                    .margin(egui::Margin::symmetric(7, 4))
                    .align(egui::Align2::LEFT_CENTER)
            };
            let tall = theme::ROW + 4.0;
            let name = field(&mut now.name, &hint).font(theme::display(16.0));
            ui.add_sized([wide, tall], name)
                .accessible_name("Report name");
            let note = field(&mut now.note, "A note for the reader");
            ui.add_sized([ui.available_width(), tall], note)
                .accessible_name("Note for the reader");
        });
        step
    }

    fn options(&mut self, cx: &Cx, of: &Report) -> Options {
        let model = &cx.state.model;
        let tier = &of.analysis.tier;
        let key = (cx.stage, cx.view.clone(), tier.clone());
        let all = || {
            let all = Axis::all(model, tier).into_iter();
            all.map(|a| (a.clone(), a.name(model, tier))).collect()
        };
        let mut options = self.options.get(key, all).clone();
        if of.against.as_ref().is_some_and(other_months) {
            options.retain(|(axis, _)| !axis.is_time());
        }
        options
    }

    /// The question, in the order in which one would say it.
    fn sentence(&mut self, ui: &mut Ui, cx: &mut Cx, now: &mut Report) {
        let state = cx.state.clone();
        let model = &state.model;
        let options = self.options(cx, now);
        let compares = now.against.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label("At tier");
            let mut tier = now.analysis.tier.clone();
            let mut tiers: Vec<(Id, String)> = model
                .tiers
                .iter()
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect();
            if !tiers.iter().any(|(id, _)| *id == tier) {
                tiers.push((tier.clone(), format!("{tier}, removed")));
            }
            if choose(ui, "Tier of the report", &mut tier, &tiers, 150.0) {
                move_to(&mut now.analysis, model, tier);
            }
            levels(ui, &mut now.analysis, model, &options);
            side(ui, cx, now, &options);
        });

        ui.horizontal_wrapped(|ui| {
            ui.label("Counting");
            let tier = Axis::Object.name(model, &now.analysis.tier);
            let include = [
                (Include::Everything, "the whole ledger".to_string()),
                (Include::Allocated, format!("what reached {tier}")),
                (Include::Unallocated, "unallocated cost only".to_string()),
            ];
            choose(
                ui,
                "Which cost to count",
                &mut now.analysis.include,
                &include,
                180.0,
            );
            self.chips(ui, cx, now);
        });

        ui.horizontal_wrapped(|ui| {
            let quiet = |ui: &mut Ui, text: &str| {
                let color = palette(ui).weak;
                ui.label(RichText::new(text).color(color));
            };
            let a = &mut now.analysis;
            quiet(ui, "Rows");
            let mut top = vec![(None, "all".to_string())];
            let usual = [5, 8, 10, 15, 20, 50];
            let own = a.top.filter(|t| !usual.contains(t));
            top.extend(
                usual
                    .into_iter()
                    .chain(own)
                    .map(|n| (Some(n), format!("the largest {n}"))),
            );
            choose(ui, "How many rows", &mut a.top, &top, 104.0);
            quiet(ui, "sorted by");
            let mut sort = vec![(SortBy::Value, "size".to_string())];
            if compares {
                sort.push((SortBy::Change, "change".into()));
            }
            sort.push((SortBy::Name, "name".into()));
            choose(ui, "Order of the rows", &mut a.sort, &sort, 76.0);
            if a.columns.is_some() {
                quiet(ui, "Figures as");
                let show = [
                    (Show::Amounts, "amounts".to_string()),
                    (Show::ShareOfRow, "shares of the row".into()),
                    (Show::ShareOfColumn, "shares of the column".into()),
                ];
                choose(ui, "Figures as", &mut now.show, &show, 140.0);
            }
            quiet(ui, "Chart");
            let mut chart = vec![(Chart::Auto, "chosen for you".to_string())];
            if !compares {
                chart.push((Chart::Bars, "bars".into()));
                chart.push((Chart::Stacked, "divided bars".into()));
                chart.push((Chart::Lines, "lines over time".into()));
            }
            chart.push((Chart::None, "none".into()));
            if compares && now.chart != Chart::None {
                now.chart = Chart::Auto;
            }
            choose(ui, "Kind of chart", &mut now.chart, &chart, 116.0);
        });
    }

    /// The filters, each with a way to change and to remove it.
    fn chips(&mut self, ui: &mut Ui, cx: &mut Cx, now: &mut Report) {
        let model = &cx.state.model;
        let a = &mut now.analysis;
        if !a.filters.is_empty() {
            let key = (cx.stage, cx.view.clone(), a.clone());
            let words = self.filters.get(key, || {
                let runs = cx.results.map_or(vec![], |r| refs(&r.runs));
                filter_words(&runs, a)
            });
            let mut gone = None;
            for (i, filter) in a.filters.iter().enumerate() {
                let axis = filter.axis.name(model, &a.tier);
                let text = words.get(i).unwrap_or(&axis);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let fill = palette(ui).accent_soft;
                    let mut short: String = text.chars().take(56).collect();
                    if short.len() < text.len() {
                        short.push('…');
                    }
                    let change = ui
                        .add(Button::new(short).fill(fill))
                        .on_hover_text(text)
                        .accessible_name(format!("Change filter {text}"));
                    crate::widgets::focus_ring(ui, &change);
                    if change.clicked() {
                        self.picker = Some(Picker {
                            axis: filter.axis.clone(),
                            name: axis.clone(),
                            at: Some(i),
                            keys: filter.keys.iter().cloned().collect(),
                            except: filter.except,
                            search: String::new(),
                            sheet: Sheet::default(),
                        });
                    }
                    let remove = ui
                        .add(Button::new("×").fill(fill))
                        .accessible_name(format!("Remove filter {text}"));
                    crate::widgets::focus_ring(ui, &remove);
                    if remove.clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                a.filters.remove(i);
            }
        }
        let options = self.options(cx, now);
        if let Some((axis, name)) = axis_menu(ui, "Add a filter", "Filter by", &options) {
            self.picker = Some(Picker {
                axis,
                name,
                at: None,
                keys: BTreeSet::new(),
                except: false,
                search: String::new(),
                sheet: Sheet::default(),
            });
        }
    }

    /// The members to filter by, with what each costs in this very report.
    fn pick(&mut self, ui: &mut Ui, cx: &mut Cx, now: &mut Report) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let mut analysis = Analysis::new(&now.analysis.tier, vec![picker.axis.clone()]);
        analysis.include = now.analysis.include;
        let others = now.analysis.filters.iter().enumerate();
        analysis.filters = others
            .filter(|(i, _)| Some(*i) != picker.at)
            .map(|(_, f)| f.clone())
            .collect();
        let question = asking(analysis);
        picker.sheet.ask(ui, cx, cx.view, &question);
        let answer = picker.sheet.answer(&question);
        let (mut done, mut apply) = (false, false);
        let response = dialog(ui, "filter").show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            let title = format!("Filter by {}", lower(&picker.name));
            ui.label(RichText::new(title).font(theme::display(18.0)));
            ui.horizontal(|ui| {
                ui.radio_value(&mut picker.except, false, "Only these");
                ui.radio_value(&mut picker.except, true, "All but these");
            });
            search(ui, "Search members", &mut picker.search, 420.0);
            let Some(answer) = answer else {
                match picker.sheet.trouble() {
                    Some(problem) => {
                        ui.colored_label(palette(ui).error, problem);
                    }
                    None => waiting_line(ui),
                }
                done = ui.button("Cancel").clicked();
                return;
            };
            let wanted = fold(&picker.search);
            let rows: Vec<&PivotRow> = answer
                .pivot
                .rows
                .iter()
                .filter(|r| fold(&r.member.name).contains(&wanted))
                .collect();
            ui.horizontal(|ui| {
                if ui.button("Select all shown").clicked() {
                    picker
                        .keys
                        .extend(rows.iter().map(|r| r.member.key.clone()));
                }
                if ui.button("Clear selection").clicked() {
                    picker.keys.clear();
                }
                let chosen = format!("{} selected", crate::widgets::count(picker.keys.len()));
                ui.label(RichText::new(chosen).color(palette(ui).weak));
            });
            if rows.is_empty() {
                weak(ui, "Nothing matches.");
            }
            ScrollArea::vertical()
                .max_height(300.0)
                .auto_shrink([false, true])
                .show_rows(ui, theme::ROW, rows.len(), |ui, range| {
                    for row in &rows[range] {
                        let key = &row.member.key;
                        let mut on = picker.keys.contains(key);
                        let cost = Figure::Amount(row.total());
                        ui.horizontal(|ui| {
                            ui.set_min_height(theme::ROW - ui.spacing().item_spacing.y);
                            if ui.add(Checkbox::new(&mut on, &row.member.name)).changed()
                                && !picker.keys.remove(key)
                            {
                                picker.keys.insert(key.clone());
                            }
                            let right = egui::Layout::right_to_left(egui::Align::Center);
                            ui.with_layout(right, |ui| {
                                ui.add_space(12.0);
                                weak(ui, figure_words(cost, answer.decimals).0);
                            });
                        });
                    }
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                apply = primary(ui, !picker.keys.is_empty(), "Apply filter").clicked();
                done = ui.button("Cancel").clicked();
            });
        });
        if apply {
            let filter = Filter {
                axis: picker.axis.clone(),
                keys: picker.keys.iter().cloned().collect(),
                except: picker.except,
            };
            let filters = &mut now.analysis.filters;
            match picker.at.filter(|i| *i < filters.len()) {
                Some(i) => filters[i] = filter,
                None => filters.push(filter),
            }
        }
        if apply || done || response.should_close() {
            self.picker = None;
        }
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut Cx, now: &mut Report) {
        self.sheet.ask(ui, cx, cx.view, now);
        if !self.trail.is_empty() {
            ui.horizontal(|ui| {
                if ui.button("Back").clicked()
                    && let Some((before, folded)) = self.trail.pop()
                {
                    self.folded = folded;
                    *now = Report {
                        name: now.name.clone(),
                        note: now.note.clone(),
                        ..before
                    };
                }
                if let Some((before, _)) = self.trail.last() {
                    let to = format!("to {}", title(before, cx.doc.state()));
                    ui.label(RichText::new(to).color(palette(ui).weak));
                }
            });
        }
        if let Some(problem) = self.sheet.trouble() {
            ui.label(bold("This report cannot be read"));
            ui.colored_label(palette(ui).error, problem);
            weak(ui, "Choose something else above, or remove the report.");
            return;
        }
        let Some(answer) = self.sheet.answer(now) else {
            return waiting_line(ui);
        };
        let fresh = self.sheet.is_current();
        fade(ui, ui.scope_id().with("fade"), !fresh);
        if answer.pivot.rows.is_empty() {
            return empty(
                ui,
                "Nothing to show",
                "No cost of these months passes the filters.",
            );
        }
        let options = self.options(cx, &answer.report);
        let mut drill: Option<(Drill, Spot)> = None;
        let mut menu = |popup: Popup, answer: &Answer, row, column| {
            popup.show(|ui| {
                ui.set_width(270.0);
                if !fresh {
                    return weak(ui, "Calculating…");
                }
                let Some(spot) = spot(answer, row, column) else {
                    return weak(ui, "This figure is gone.");
                };
                if let Some(what) = drill_menu(ui, answer, &spot, &options) {
                    drill = Some((what, spot));
                    // The keyboard does not close it by itself.
                    ui.close();
                }
                ui.response()
            });
        };
        // The chart moves with the table when there is no room for both.
        let room = ui.available_height();
        let (sheet, folded, clicked) = (&mut self.sheet, &mut self.folded, &mut self.spot);
        let mut both = |ui: &mut Ui, height: &dyn Fn(&Ui) -> f32| {
            sheet::notes(ui, &answer);
            if let Some((response, spot)) = sheet.chart(ui, now, Sense::CLICK) {
                let opens = response.clicked() && spot.is_some();
                if let Some(spot) = spot.filter(|_| opens) {
                    *clicked = Some((spot.row, spot.column));
                }
                if let Some((row, column)) = *clicked {
                    let popup = Popup::menu(&response)
                        .open_memory(opens.then_some(egui::SetOpenCommand::Bool(true)))
                        .at_pointer_fixed();
                    menu(popup, &answer, row, column);
                }
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                let hint = "Click a figure or a name to break it down, filter by it or see its \
                            ledger lines.";
                ui.label(
                    RichText::new(hint)
                        .font(theme::small())
                        .color(palette(ui).weak),
                );
                if answer.levels.len() > 1 {
                    let parents = || answer.pivot.rows.iter().filter(|r| r.is_parent);
                    if folded.is_empty() && ui.button("Collapse all").clicked() {
                        folded.extend(parents().map(|r| {
                            let own = std::iter::once(&r.member.key);
                            r.above.iter().chain(own).cloned().collect::<Vec<Key>>()
                        }));
                    } else if !folded.is_empty() && ui.button("Expand all").clicked() {
                        folded.clear();
                    }
                }
            });
            let height = height(ui);
            let mut on = |response: &Response, answer: &Answer, row, column| {
                menu(Popup::menu(response), answer, row, column);
            };
            let size = vec2(ui.available_width(), height);
            ui.allocate_ui(size, |ui| {
                sheet.table(ui, now, usize::MAX, height, folded, Some(&mut on));
            });
        };
        let tall = ui.scope_id().with("chart height");
        let chart: f32 = ui.data(|d| d.get_temp(tall)).unwrap_or(0.0);
        let least = theme::ROW * 8.0;
        if chart + least > room {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let top = ui.cursor().top();
                    both(ui, &|ui| {
                        let chart = ui.cursor().top() - top;
                        ui.data_mut(|d| d.insert_temp(tall, chart));
                        (room - theme::ROW).max(least)
                    });
                });
        } else {
            let top = ui.cursor().top();
            both(ui, &|ui| {
                let chart = ui.cursor().top() - top;
                ui.data_mut(|d| d.insert_temp(tall, chart));
                ui.available_height()
            });
        }
        if let Some((what, spot)) = drill {
            self.drill(cx, now, &answer, &what, &spot);
        }
    }

    fn drill(&mut self, cx: &mut Cx, now: &mut Report, answer: &Answer, what: &Drill, spot: &Spot) {
        if matches!(what, Drill::Lines) {
            return cx.act(Action::Behind(Box::new(cell(answer, spot))));
        }
        let folded = std::mem::take(&mut self.folded);
        self.trail.push((now.clone(), folded));
        let a = &mut now.analysis;
        match what {
            Drill::BreakDown(axis) => {
                keep_only(a, spot);
                a.rows = vec![axis.clone()];
                let used = |c: &Axis| c == axis || spot.at.iter().any(|(at, ..)| at == c);
                if a.columns.as_ref().is_some_and(used) {
                    a.columns = None;
                }
            }
            Drill::Only => keep_only(a, spot),
            Drill::LeaveOut(i) => {
                let (axis, key, _) = &spot.at[*i];
                leave_out(a, axis, key);
            }
            Drill::ShowAll => a.top = None,
            Drill::Lines => unreachable!("answered above"),
        }
    }
}

/// Keeps the members of a figure. What else was said about their kind no longer matters.
fn keep_only(a: &mut Analysis, spot: &Spot) {
    for (axis, key, _) in &spot.at {
        a.filters.retain(|f| f.axis != *axis);
        a.filters.push(Filter {
            axis: axis.clone(),
            keys: vec![key.clone()],
            except: false,
        });
    }
}

fn leave_out(a: &mut Analysis, axis: &Axis, key: &Key) {
    let known = a.filters.iter_mut().find(|f| f.axis == *axis && f.except);
    match known {
        Some(filter) => filter.keys.push(key.clone()),
        None => a.filters.push(Filter {
            axis: axis.clone(),
            keys: vec![key.clone()],
            except: true,
        }),
    }
}

/// Another tier. What only the tier before had a meaning for goes.
fn move_to(a: &mut Analysis, model: &Model, tier: Id) {
    let known = Axis::all(model, &tier);
    a.tier = tier;
    a.rows.retain(|r| known.contains(r));
    if a.rows.is_empty() {
        a.rows.push(Axis::Object);
    }
    a.columns.take_if(|c| !known.contains(c));
    a.filters
        .retain(|f| known.contains(&f.axis) && !matches!(f.axis, Axis::Object | Axis::Group));
}

fn spot(answer: &Answer, row: Option<usize>, column: Option<usize>) -> Option<Spot> {
    let pivot = &answer.pivot;
    let question = &answer.report.analysis;
    let mut at = Vec::new();
    let cells = match row {
        None => &pivot.totals,
        Some(row) => {
            let found = pivot.rows.get(row)?;
            for (axis, r) in question.rows.iter().zip(above(answer, row)) {
                let member = &pivot.rows[r].member;
                at.push((axis.clone(), member.key.clone(), member.name.clone()));
            }
            &found.cells
        }
    };
    if let (Some(axis), Some(column)) = (&question.columns, column) {
        let member = pivot.columns.get(column)?;
        at.push((axis.clone(), member.key.clone(), member.name.clone()));
    }
    Some(Spot {
        at,
        shown: match column {
            Some(column) => *cells.get(column)?,
            None if pivot.compares => *cells.last()?,
            None => cells.iter().copied().sum(),
        },
        before: pivot.compares && column == Some(0),
    })
}

/// What the trace panel needs to explain a figure.
#[cfg(test)]
pub fn behind(answer: &Answer, row: Option<usize>, column: Option<usize>) -> Option<Behind> {
    spot(answer, row, column).map(|s| cell(answer, &s))
}

fn cell(answer: &Answer, spot: &Spot) -> Behind {
    let question = &answer.report;
    let at = spot.at.iter().map(|(a, k, _)| (a.clone(), k.clone()));
    Behind {
        title: words(spot),
        filters: answer.filters.clone(),
        analysis: question.analysis.clone(),
        against: question.against.clone().filter(|_| spot.before),
        at: at.collect(),
        shown: spot.shown,
        parts: answer.pivot.columns.len() * answer.levels.len(),
    }
}

fn words(spot: &Spot) -> String {
    let names: Vec<&str> = spot.at.iter().map(|(.., name)| name.as_str()).collect();
    if names.is_empty() {
        "Everything in this report".into()
    } else {
        names.join(", ")
    }
}

fn drill_menu(ui: &mut Ui, answer: &Answer, spot: &Spot, options: &Options) -> Option<Drill> {
    let question = &answer.report.analysis;
    let mut out = None;
    ui.add(egui::Label::new(bold(words(spot))).wrap());
    let amount = figure_words(Figure::Amount(spot.shown), answer.decimals).0;
    weak(ui, format!("{amount} {}", answer.currency));
    ui.separator();
    if spot.at.iter().any(|(_, key, _)| *key == Key::Others) {
        weak(ui, "These are many members added together.");
        if question.top.is_some() && ui.button("Show all").clicked() {
            out = Some(Drill::ShowAll);
        }
        return out;
    }
    if ui.button("Show ledger lines").clicked() {
        out = Some(Drill::Lines);
    }
    if !spot.at.is_empty() {
        if ui.button("Only this").clicked() {
            out = Some(Drill::Only);
        }
        for (i, (_, _, name)) in spot.at.iter().enumerate() {
            let text = format!("Leave out {name}");
            if ui.add(Button::new(&text).truncate()).clicked() {
                out = Some(Drill::LeaveOut(i));
            }
        }
    }
    ui.separator();
    weak(ui, "Break down by");
    ScrollArea::vertical().max_height(230.0).show(ui, |ui| {
        for (axis, name) in options {
            // One member cannot be told apart from itself.
            if spot.at.iter().any(|(at, ..)| at == axis) || question.columns.as_ref() == Some(axis)
            {
                continue;
            }
            let button = ui.add(Button::new(name).truncate());
            if button
                .accessible_name(format!("Break down by {name}"))
                .clicked()
            {
                out = Some(Drill::BreakDown(axis.clone()));
            }
        }
    });
    out
}

/// A button with a list of what cost can be told apart by.
fn axis_menu(
    ui: &mut Ui,
    text: &str,
    verb: &str,
    options: &[(Axis, String)],
) -> Option<(Axis, String)> {
    let mut out = None;
    ui.menu_button(text, |ui| {
        ui.set_width(230.0);
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (axis, name) in options {
                let button = ui.add(Button::new(name).truncate());
                if button.accessible_name(format!("{verb} {name}")).clicked() {
                    out = Some((axis.clone(), name.clone()));
                    ui.close();
                }
            }
        });
    });
    out
}

/// What the rows are, outermost first.
fn levels(ui: &mut Ui, a: &mut Analysis, model: &Model, options: &Options) {
    let tier = &a.tier.clone();
    let used: Vec<Axis> = a.rows.iter().chain(&a.columns).cloned().collect();
    let free = |own: Option<&Axis>| -> Options {
        let mut list: Options = options
            .iter()
            .filter(|(axis, _)| Some(axis) == own || !used.contains(axis))
            .cloned()
            .collect();
        if let Some(own) = own.filter(|own| !list.iter().any(|(axis, _)| axis == *own)) {
            let name = own.name(model, tier);
            list.push((own.clone(), format!("{name}, removed")));
        }
        list
    };
    let several = a.rows.len() > 1;
    let (mut gone, mut up) = (None, None);
    for i in 0..a.rows.len() {
        ui.label(if i == 0 { "show cost by" } else { "then by" });
        let list = free(Some(&a.rows[i]));
        let name = format!("Rows, level {}", i + 1);
        choose(ui, &name, &mut a.rows[i], &list, 150.0);
        if several {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.spacing_mut().button_padding.x = 6.0;
                if i > 0
                    && ui
                        .button("←")
                        .accessible_name(format!("Move level {} outwards", i + 1))
                        .on_hover_text("Move this level outwards")
                        .clicked()
                {
                    up = Some(i);
                }
                if ui
                    .button("×")
                    .accessible_name(format!("Remove level {}", i + 1))
                    .on_hover_text("Remove this level")
                    .clicked()
                {
                    gone = Some(i);
                }
            });
        }
    }
    if let Some(i) = up {
        a.rows.swap(i, i - 1);
    }
    if let Some(i) = gone {
        a.rows.remove(i);
    }
    if a.rows.len() < MAX_ROW_AXES
        && let Some((axis, _)) = axis_menu(ui, "Add a level", "Then by", &free(None))
    {
        a.rows.push(axis);
    }
}

/// Columns, or what the figures are held against.
fn side(ui: &mut Ui, cx: &Cx, now: &mut Report, options: &Options) {
    let state = cx.doc.state();
    let before = match (&now.against, &now.analysis.columns) {
        (Some(against), _) => Side::Against(against.clone()),
        (_, Some(axis)) => Side::Columns(axis.clone()),
        _ => Side::Nothing,
    };
    let mut list = vec![(Side::Nothing, "in one column".to_string())];
    let versions = state.versions.iter().filter(|v| {
        // Against itself there is only something to see from within a scenario.
        v.id != cx.view.version || cx.view.scenario.is_some()
    });
    let a = &now.analysis;
    let by_time = (a.rows.iter().chain(a.filters.iter().map(|f| &f.axis))).any(Axis::is_time);
    let all = versions
        .map(|v| Against::Version(v.id.clone()))
        .chain([Against::PreviousPeriods, Against::PreviousYear])
        .filter(|a| !(by_time && other_months(a)));
    list.extend(all.map(|a| (Side::Against(a.clone()), against_words(state, &a))));
    list.extend(
        options
            .iter()
            .filter(|(axis, _)| !now.analysis.rows.contains(axis))
            .map(|(axis, name)| {
                let text = format!("in columns by {}", lower(name));
                (Side::Columns(axis.clone()), text)
            }),
    );
    if !list.iter().any(|(s, _)| *s == before) {
        let text = match &before {
            Side::Against(a) => against_words(state, a),
            Side::Columns(axis) => {
                let name = axis.name(&state.model, &now.analysis.tier);
                format!("in columns by {name}, removed")
            }
            Side::Nothing => String::new(),
        };
        list.push((before.clone(), text));
    }
    let mut chosen = before;
    if !choose(ui, "Columns or comparison", &mut chosen, &list, 230.0) {
        return;
    }
    (now.analysis.columns, now.against) = match chosen {
        Side::Nothing => (None, None),
        Side::Columns(axis) => (Some(axis), None),
        Side::Against(against) => (None, Some(against)),
    };
    now.analysis.sort = match (&now.against, now.analysis.sort) {
        (Some(_), SortBy::Value) => SortBy::Change,
        (None, SortBy::Change) => SortBy::Value,
        (_, sort) => sort,
    };
}
