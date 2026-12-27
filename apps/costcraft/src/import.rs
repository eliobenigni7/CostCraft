//! Reading a file in: what was detected and what is still open, the mapping, a check, then the
//! import as one undoable change.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use costcraft_core::*;
use costcraft_io as io;
use egui::{Label, RichText, ScrollArea, Ui};

use crate::app::{Action, Cx};
use crate::editors::{new_id, typed};
use crate::files::Ask;
use crate::jobs::spawn;
use crate::results::View;
use crate::theme::{self, palette};
use crate::widgets::{
    Table, bold, captioned, choose, col, empty, field, grouped, input, page_title, plural, primary,
    read_number, section, weak,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Ledger,
    Metrics,
    Objects,
    Taxonomy,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Ledger => "Import a ledger",
            Kind::Metrics => "Import metrics",
            Kind::Objects => "Import cost objects",
            Kind::Taxonomy => "Import a taxonomy",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Kind::Ledger => {
                "A CSV file or Excel workbook with one recorded cost in each row. Every line is \
                 kept as it is."
            }
            Kind::Metrics => {
                "A CSV file or Excel workbook with one measured value in each row: the cost \
                 object, the value and, if it varies, the metric and period."
            }
            Kind::Objects => {
                "A CSV file with the columns id, name and tier, and if you like parent, \
                 pass_through, aliases (separated by |) and any dimension by its id."
            }
            Kind::Taxonomy => {
                "A CSV file with the columns id, name and, for lower categories, parent. Import \
                 only a taxonomy you are entitled to use."
            }
        }
    }
}

type Read = Result<(Arc<io::SourceFile>, Option<io::Inspection>), String>;
type Checked = Result<io::Imported, io::Error>;

pub struct ImportWizard {
    kind: Kind,
    reading: Option<Receiver<Read>>,
    checking: Option<Receiver<Checked>>,
    file: Option<Arc<io::SourceFile>>,
    problem: Option<String>,
    inspection: Option<io::Inspection>,
    /// The known source this file was recognised as, whose mapping is used.
    known: Option<Id>,
    profile: ImportProfile,
    /// The format the sample was read with.
    inspected: TextFormat,
    version: Id,
    control_total: Option<Decimal>,
    options: io::ImportOptions,
    /// The revision it was checked against, and what came out.
    checked: Option<(u64, Checked)>,
    /// What came out should scroll into view, once.
    reveal: bool,
    taxonomy: (String, String),
}

impl ImportWizard {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            reading: None,
            checking: None,
            file: None,
            problem: None,
            inspection: None,
            known: None,
            profile: ImportProfile {
                id: String::new(),
                format: TextFormat::default(),
                content: ImportContent::Metrics {
                    metric: Input::Fixed(String::new()),
                    period: Input::Fixed(String::new()),
                    object: String::new(),
                    to: None,
                    value: String::new(),
                },
            },
            inspected: TextFormat::default(),
            version: String::new(),
            control_total: None,
            options: io::ImportOptions::default(),
            checked: None,
            reveal: false,
            taxonomy: (String::new(), "1".into()),
        }
    }

    fn guess(&self) -> Option<io::Guess> {
        match self.kind {
            Kind::Ledger => Some(io::Guess::Ledger),
            Kind::Metrics => Some(io::Guess::Metrics),
            Kind::Objects | Kind::Taxonomy => None,
        }
    }

    pub fn read(&mut self, ctx: &egui::Context, path: PathBuf, model: Arc<Model>) {
        *self = Self::new(self.kind);
        let guess = self.guess();
        self.reading = Some(spawn(ctx, move || {
            let file = Arc::new(io::read_source(&path).map_err(|e| e.to_string())?);
            let inspection = guess
                .map(|g| io::inspect(&file, g, &model, None))
                .transpose()
                .map_err(|e| e.to_string())?;
            Ok((file, inspection))
        }));
    }

    /// Reads the sample again, the way the user says the file is written.
    fn inspect(&mut self, ctx: &egui::Context, model: &Arc<Model>, format: TextFormat) {
        let (Some(file), Some(guess)) = (self.file.clone(), self.guess()) else {
            return;
        };
        let model = model.clone();
        self.reading = Some(spawn(ctx, move || {
            let seen = io::inspect(&file, guess, &model, Some(&format));
            Ok((file, Some(seen.map_err(|e| e.to_string())?)))
        }));
    }

    /// Takes in finished background work.
    fn collect(&mut self, cx: &Cx) {
        if let Some(reading) = self.reading.take() {
            match reading.try_recv() {
                Err(TryRecvError::Empty) => self.reading = Some(reading),
                Err(TryRecvError::Disconnected) => {
                    self.problem = Some("CostCraft met an internal error while reading.".into());
                }
                Ok(Err(problem)) => self.problem = Some(problem),
                Ok(Ok((file, inspection))) => {
                    self.problem = None;
                    self.file = Some(file);
                    if let Some(inspection) = inspection {
                        self.take_inspection(cx, inspection);
                    }
                }
            }
        }
        if let Some(checking) = self.checking.take() {
            match checking.try_recv() {
                Err(TryRecvError::Empty) => self.checking = Some(checking),
                Err(TryRecvError::Disconnected) => {
                    self.problem = Some("CostCraft met an internal error while checking.".into());
                }
                Ok(result) => {
                    self.checked = Some((cx.doc.revision(), result));
                    self.reveal = true;
                }
            }
        }
        if self.version.is_empty() {
            self.version = cx.view.version.clone();
        }
    }

    fn take_inspection(&mut self, cx: &Cx, seen: io::Inspection) {
        let model = &cx.doc.state().model;
        let same_headers = self
            .inspection
            .as_ref()
            .is_some_and(|old| old.headers == seen.headers);
        self.inspected = seen.format.clone();
        if self.inspection.is_none() {
            let recognised = model
                .import_profiles
                .iter()
                .find(|p| fits(p, self.kind, &seen.headers));
            if let Some(profile) = recognised {
                self.known = Some(profile.id.clone());
                self.profile = profile.clone();
            } else {
                let name = self.file.as_ref().map_or("", |f| {
                    f.file_name.rsplit_once('.').map_or("", |(stem, _)| stem)
                });
                let taken = |id: &str| model.import_profiles.iter().any(|p| p.id == id);
                self.profile = ImportProfile {
                    id: new_id(name, taken),
                    format: seen.format.clone(),
                    content: seen.content.clone(),
                };
            }
        } else {
            self.profile.format = seen.format.clone();
            if !same_headers {
                self.profile.content = seen.content.clone();
            }
        }
        self.inspection = Some(seen);
        self.checked = None;
    }

    /// Draws the page. True when the user is done with it.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        self.collect(cx);
        let mut close = false;
        page_title(ui, self.kind.title(), self.kind.about());
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if cx.view.scenario.is_some() {
                    weak(ui, "An import changes the file itself, not the scenario.");
                }
                close = self.file_line(ui, cx);
                if let Some(problem) = &self.problem {
                    ui.colored_label(palette(ui).error, problem);
                }
                if self.file.is_none() {
                    return;
                }
                let before = (
                    self.profile.clone(),
                    self.version.clone(),
                    self.control_total,
                    self.options.skip_unreadable,
                    self.options.replace,
                    self.taxonomy.clone(),
                );
                match self.kind {
                    Kind::Ledger | Kind::Metrics => self.mapping(ui, cx),
                    Kind::Objects => {}
                    Kind::Taxonomy => {
                        ui.add_space(8.0);
                        field(ui, "Name of the taxonomy", &mut self.taxonomy.0, 280.0);
                        field(ui, "Edition", &mut self.taxonomy.1, 120.0);
                    }
                }
                let after = (
                    self.profile.clone(),
                    self.version.clone(),
                    self.control_total,
                    self.options.skip_unreadable,
                    self.options.replace,
                    self.taxonomy.clone(),
                );
                if before != after {
                    self.checked = None;
                }
                if self.guess().is_some() && self.inspection.is_none() {
                    return;
                }
                close |= self.outcome(ui, cx);
                ui.add_space(24.0);
            });
        close
    }

    /// True when the user gives up.
    fn file_line(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let mut close = false;
        ui.horizontal(|ui| {
            let text = if self.file.is_some() {
                "Choose another file…"
            } else {
                "Choose a file…"
            };
            let clicked = if self.file.is_some() {
                ui.button(text).clicked()
            } else {
                primary(ui, self.reading.is_none(), text).clicked()
            };
            close = ui.button("Cancel").clicked();
            if clicked {
                cx.act(Action::Ask(Ask::Source));
            }
            if let Some(file) = &self.file {
                ui.label(bold(&file.file_name));
                let again = cx
                    .doc
                    .state()
                    .batches
                    .iter()
                    .find(|b| b.sha256 == file.sha256);
                if let Some(batch) = again {
                    ui.colored_label(
                        palette(ui).error,
                        format!(
                            "This very file was imported before, into {} {}.",
                            batch.version, batch.period
                        ),
                    );
                }
            }
            if self.reading.is_some() {
                ui.spinner();
                weak(ui, "Reading…");
            }
        });
        close
    }

    fn mapping(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(seen) = self.inspection.clone() else {
            return;
        };
        let model = cx.doc.state().model.clone();
        if let Some(known) = &self.known {
            weak(
                ui,
                format!("Recognised as the source “{known}”, and read the way it was last time."),
            );
        } else if !seen.questions.is_empty() {
            section(ui, "Please confirm");
            for question in &seen.questions {
                ui.horizontal(|ui| {
                    ui.label(bold("?"));
                    ui.add(Label::new(question).wrap());
                });
            }
        }

        section(ui, "How the file is written");
        self.format(ui, &seen);
        if self.profile.format != self.inspected && self.reading.is_none() {
            let format = self.profile.format.clone();
            self.inspect(ui.ctx(), &model, format);
        }

        section(ui, "First rows");
        let headers = &seen.headers;
        let content = self.profile.content.clone();
        let used = used_columns(&content);
        let columns = headers
            .iter()
            .map(|h| {
                let mark = if used.contains(&h.as_str()) {
                    ""
                } else {
                    " (not read)"
                };
                col(format!("{h}{mark}"), 118.0)
            })
            .collect();
        let shown = seen.sample.len().min(6);
        ui.push_id("sample", |ui| {
            Table::new("rows", columns)
                .max_height(shown as f32 * theme::ROW)
                .show(ui, shown, |row, i| {
                    for (at, header) in headers.iter().enumerate() {
                        let text = seen.sample[i].get(at).map_or("", |v| v.as_str());
                        if used.contains(&header.as_str()) {
                            row.text(text);
                        } else {
                            row.weak(text);
                        }
                    }
                });
        });

        section(ui, "What each column means");
        let mut add_dimension = None;
        match &mut self.profile.content {
            ImportContent::Ledger {
                amount,
                currency,
                period,
                dimensions,
            } => {
                amount_columns(ui, headers, amount);
                ui.horizontal_top(|ui| {
                    source_of(ui, "Currency", headers, currency, "EUR");
                    source_of(ui, "Date or period", headers, period, "2026-03");
                });
                ui.add_space(8.0);
                ui.label(bold("Dimensions"));
                ui.horizontal_wrapped(|ui| {
                    let mut options = vec![(String::new(), "Not in this file".to_string())];
                    options.extend(headers.iter().map(|h| (h.clone(), h.clone())));
                    for d in &model.dimensions {
                        let mut column = dimensions.get(&d.id).cloned().unwrap_or_default();
                        captioned(ui, &d.name, |ui| {
                            choose(
                                ui,
                                &format!("Column of {}", d.name),
                                &mut column,
                                &options,
                                170.0,
                            );
                        });
                        if column.is_empty() {
                            dimensions.remove(&d.id);
                        } else {
                            dimensions.insert(d.id.clone(), column);
                        }
                    }
                });
                let left: Vec<&String> = headers
                    .iter()
                    .filter(|h| !used.contains(&h.as_str()) && !h.trim().is_empty())
                    .collect();
                if !left.is_empty() {
                    ui.add_space(6.0);
                    weak(
                        ui,
                        "Columns not read yet. Rules can only use what is kept as a dimension.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        for header in left {
                            if ui
                                .button(format!("Keep “{header}”"))
                                .on_hover_text("Adds a dimension to the model for this column")
                                .clicked()
                            {
                                add_dimension = Some(header.clone());
                            }
                        }
                    });
                }
            }
            ImportContent::Metrics {
                metric,
                period,
                object,
                to,
                value,
            } => {
                let columns: Vec<(String, String)> =
                    headers.iter().map(|h| (h.clone(), h.clone())).collect();
                ui.horizontal_top(|ui| {
                    captioned(ui, "Cost object", |ui| {
                        choose(ui, "Column of the cost object", object, &columns, 170.0);
                    });
                    captioned(ui, "Second cost object, for pairs", |ui| {
                        let mut options = vec![(None, "None".to_string())];
                        options.extend(columns.iter().map(|(h, n)| (Some(h.clone()), n.clone())));
                        choose(ui, "Column of the second cost object", to, &options, 170.0);
                    });
                    captioned(ui, "Value", |ui| {
                        choose(ui, "Column of the value", value, &columns, 170.0);
                    });
                });
                ui.horizontal_top(|ui| {
                    source_of(ui, "Metric", headers, metric, "users");
                    source_of(ui, "Date or period", headers, period, "2026-03");
                });
            }
        }
        if let (Some(header), ImportContent::Ledger { dimensions, .. }) =
            (add_dimension, &mut self.profile.content)
        {
            let id = new_id(&header, |id| model.dimensions.iter().any(|d| d.id == id));
            dimensions.insert(id.clone(), header.clone());
            cx.act(Action::ApplyToDocument(vec![Command::PutDimension {
                dimension: Dimension { id, name: header },
            }]));
        }

        section(ui, "Where it goes");
        let versions: Vec<(Id, String)> = cx
            .doc
            .state()
            .versions
            .iter()
            .map(|v| (v.id.clone(), v.name.clone()))
            .collect();
        ui.horizontal_top(|ui| {
            captioned(ui, "Into version", |ui| {
                choose(ui, "Into version", &mut self.version, &versions, 150.0);
            });
            field(ui, "Source", &mut self.profile.id, 200.0)
                .on_hover_text("The name under which this mapping is remembered");
            captioned(ui, "Control total (optional)", |ui| {
                let show = |v: &Option<Decimal>| v.map_or(String::new(), crate::widgets::exact);
                let read = |t: &str| {
                    if t.trim().is_empty() {
                        Ok(None)
                    } else {
                        read_number(t).map(Some)
                    }
                };
                typed(
                    ui,
                    "Control total",
                    &mut self.control_total,
                    140.0,
                    show,
                    read,
                );
            });
        });
        ui.add_space(4.0);
        let replace = match self.kind {
            Kind::Ledger => "Replace earlier imports of this source in the same periods",
            _ => "Forget values of these metrics and periods that this file does not list",
        };
        ui.checkbox(&mut self.options.replace, replace);
        ui.checkbox(
            &mut self.options.skip_unreadable,
            "Leave out rows that cannot be read, and record which",
        );
    }

    fn format(&mut self, ui: &mut Ui, seen: &io::Inspection) {
        let format = &mut self.profile.format;
        ui.horizontal_wrapped(|ui| {
            if seen.sheets.is_empty() {
                captioned(ui, "Between columns", |ui| {
                    let mut list: Vec<(char, String)> = vec![
                        (',', "Comma".into()),
                        (';', "Semicolon".into()),
                        ('\t', "Tab".into()),
                        ('|', "Vertical bar".into()),
                    ];
                    if !list.iter().any(|(c, _)| *c == format.delimiter) {
                        list.push((format.delimiter, format.delimiter.to_string()));
                    }
                    choose(ui, "Between columns", &mut format.delimiter, &list, 110.0);
                });
                captioned(ui, "Characters", |ui| {
                    let list = [
                        (Encoding::Utf8, "UTF-8".to_string()),
                        (Encoding::Windows1252, "Windows (Western)".to_string()),
                    ];
                    choose(ui, "Characters", &mut format.encoding, &list, 140.0);
                });
            } else {
                captioned(ui, "Sheet", |ui| {
                    let list: Vec<(Option<String>, String)> = seen
                        .sheets
                        .iter()
                        .enumerate()
                        .map(|(i, s)| ((i > 0).then(|| s.clone()), s.clone()))
                        .collect();
                    if format.sheet.as_ref() == seen.sheets.first() {
                        format.sheet = None;
                    }
                    choose(ui, "Sheet", &mut format.sheet, &list, 160.0);
                });
            }
            captioned(ui, "Numbers", |ui| {
                let list = [
                    (DecimalMark::Point, "1,234.50".to_string()),
                    (DecimalMark::Comma, "1.234,50".to_string()),
                ];
                choose(ui, "Numbers", &mut format.decimal_mark, &list, 100.0);
            });
            captioned(ui, "Dates", |ui| {
                let list = [
                    (DateOrder::YearFirst, "Year first".to_string()),
                    (DateOrder::DayFirst, "31/03/2026".to_string()),
                    (DateOrder::MonthFirst, "03/31/2026".to_string()),
                ];
                choose(ui, "Dates", &mut format.dates, &list, 110.0);
            });
            captioned(ui, "Rows above the header", |ui| {
                ui.add(egui::DragValue::new(&mut format.skip_rows).range(0..=1000))
                    .accessible_name("Rows above the header");
            });
        });
    }

    /// The check, what it found, and the import itself. True when it was imported.
    fn outcome(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let fresh = matches!(&self.checked, Some((at, _)) if *at == cx.doc.revision());
        if !fresh {
            self.checked = None;
        }
        ui.add_space(theme::SECTION);
        let ready = self.checking.is_none() && self.reading.is_none();
        if self.checked.is_none() {
            ui.horizontal(|ui| {
                if primary(ui, ready, "Check the file").clicked() {
                    self.check(ui.ctx(), cx);
                }
                if self.checking.is_some() {
                    ui.spinner();
                    weak(ui, "Reading every row…");
                } else {
                    weak(ui, "Nothing is imported yet.");
                }
            });
            return false;
        }
        let (_, result) = self.checked.as_ref().expect("just checked");
        let mut done = false;
        let mut again = false;
        match result {
            Err(error) => {
                empty(ui, "This file cannot be imported as it is", "");
                ui.colored_label(palette(ui).error, error.to_string());
                if matches!(error, io::Error::Unreadable(_)) && !self.options.skip_unreadable {
                    weak(
                        ui,
                        "Correct the mapping above or the file. If these rows do not matter, \
                         tick “Leave out rows that cannot be read”.",
                    );
                }
                again = ui.button("Check again").clicked();
            }
            Ok(imported) => {
                section(ui, "What will be imported");
                self.summary(ui, cx, imported);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let text = format!("Import {}", self.noun(imported));
                    let ready = !imported.commands.is_empty();
                    done = primary(ui, ready, &text).clicked();
                    if !ready {
                        weak(ui, "The file has nothing to import.");
                    }
                });
            }
        }
        if std::mem::take(&mut self.reveal) {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
        if again {
            self.check(ui.ctx(), cx);
        }
        if done && let Some((_, Ok(imported))) = self.checked.take() {
            cx.act(Action::ApplyToDocument(imported.commands));
            if let (Kind::Ledger, Some(at)) = (self.kind, imported.periods.last()) {
                cx.act(Action::Look(View {
                    version: self.version.clone(),
                    from: *at,
                    to: *at,
                    scenario: None,
                }));
            }
        }
        done
    }

    fn noun(&self, imported: &io::Imported) -> String {
        match self.kind {
            Kind::Ledger => plural(imported.rows, "ledger line", "ledger lines"),
            Kind::Metrics => plural(imported.rows, "value", "values"),
            Kind::Objects => plural(imported.rows, "cost object", "cost objects"),
            Kind::Taxonomy => plural(imported.rows, "category", "categories"),
        }
    }

    fn summary(&self, ui: &mut Ui, cx: &Cx, imported: &io::Imported) {
        let decimals = cx.model().settings.decimals;
        let weak_color = palette(ui).weak;
        egui::Grid::new("summary")
            .num_columns(2)
            .spacing([24.0, 4.0])
            .show(ui, |ui| {
                let line = |ui: &mut Ui, name: &str, value: String| {
                    ui.label(RichText::new(name).color(weak_color));
                    ui.add(Label::new(bold(value)).wrap());
                    ui.end_row();
                };
                line(ui, "Rows", self.noun(imported));
                if !imported.periods.is_empty() {
                    let list: Vec<String> =
                        imported.periods.iter().map(ToString::to_string).collect();
                    line(ui, "Periods", list.join(", "));
                }
                for (name, total) in &imported.totals {
                    line(ui, &format!("Total {name}"), grouped(*total, decimals));
                }
                if !imported.rejected.is_empty() {
                    line(
                        ui,
                        "Left out",
                        plural(imported.rejected.len(), "row", "rows"),
                    );
                }
                if imported.rounded > 0 {
                    line(
                        ui,
                        "Rounded",
                        format!(
                            "{} had more than twelve decimals",
                            plural(imported.rounded, "value", "values")
                        ),
                    );
                }
                let replaced = imported
                    .commands
                    .iter()
                    .filter(|c| matches!(c, Command::RemoveBatch { .. }))
                    .count();
                if replaced > 0 {
                    line(ui, "Replaces", plural(replaced, "import", "imports"));
                }
            });
        for reject in imported.rejected.iter().take(5) {
            weak(ui, format!("Row {}: {}", reject.row, reject.reason));
        }
        if imported.rejected.len() > 5 {
            weak(
                ui,
                "All of them are listed with the import on the Ledger page.",
            );
        }
    }

    fn check(&mut self, ctx: &egui::Context, cx: &Cx) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let state = cx.doc.state().clone();
        let author = cx.author.to_string();
        let (kind, profile, version) = (self.kind, self.profile.clone(), self.version.clone());
        let options = io::ImportOptions {
            control_total: self.control_total,
            ..self.options.clone()
        };
        let (name, edition) = self.taxonomy.clone();
        self.checked = None;
        self.checking = Some(spawn(ctx, move || match kind {
            Kind::Ledger | Kind::Metrics => io::import(
                &state,
                &file,
                &profile,
                &version,
                &options,
                &author,
                &io::now(),
            ),
            Kind::Objects => {
                io::import_objects(&state.model, &file).map(|commands| plain(commands, None))
            }
            Kind::Taxonomy => {
                if name.trim().is_empty() {
                    return Err(io::Error::Import("Give the taxonomy a name".into()));
                }
                let taken = |id: &str| state.model.taxonomies.iter().any(|t| t.id == id);
                // The same name replaces the edition that is there.
                let id = state
                    .model
                    .taxonomies
                    .iter()
                    .find(|t| fold(&t.name) == fold(&name))
                    .map_or_else(|| new_id(&name, taken), |t| t.id.clone());
                let command = io::import_taxonomy(&file, &id, name.trim(), edition.trim())?;
                let rows = match &command {
                    Command::PutTaxonomy { taxonomy } => taxonomy.categories.len(),
                    _ => 0,
                };
                Ok(plain(vec![command], Some(rows)))
            }
        }));
    }
}

fn plain(commands: Vec<Command>, rows: Option<usize>) -> io::Imported {
    io::Imported {
        rows: rows.unwrap_or(commands.len()),
        commands,
        rejected: vec![],
        periods: vec![],
        totals: Default::default(),
        rounded: 0,
    }
}

pub fn used_columns(content: &ImportContent) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    fn column(i: &Input) -> Option<&str> {
        match i {
            Input::Column(c) => Some(c),
            Input::Fixed(_) => None,
        }
    }
    match content {
        ImportContent::Ledger {
            amount,
            currency,
            period,
            dimensions,
        } => {
            match amount {
                AmountColumns::Signed(c) => out.push(c),
                AmountColumns::DebitCredit { debit, credit } => out.extend([&**debit, credit]),
            }
            out.extend(column(currency));
            out.extend(column(period));
            out.extend(dimensions.values().map(String::as_str));
        }
        ImportContent::Metrics {
            metric,
            period,
            object,
            to,
            value,
        } => {
            out.extend(column(metric));
            out.extend(column(period));
            out.extend([object.as_str(), value]);
            out.extend(to.as_deref());
        }
    }
    out
}

/// Whether a known source could be what this file is: it has every column the source reads.
fn fits(profile: &ImportProfile, kind: Kind, headers: &[String]) -> bool {
    let same_kind =
        matches!(profile.content, ImportContent::Ledger { .. }) == (kind == Kind::Ledger);
    same_kind
        && used_columns(&profile.content)
            .iter()
            .all(|c| headers.iter().any(|h| fold(h) == fold(c)))
}

fn amount_columns(ui: &mut Ui, headers: &[String], amount: &mut AmountColumns) {
    let columns: Vec<(String, String)> = headers.iter().map(|h| (h.clone(), h.clone())).collect();
    ui.horizontal_top(|ui| {
        let mut two = matches!(amount, AmountColumns::DebitCredit { .. });
        captioned(ui, "Amounts are in", |ui| {
            let list = [
                (false, "One column".to_string()),
                (true, "Debit and credit".to_string()),
            ];
            if choose(ui, "Amounts are in", &mut two, &list, 150.0) {
                *amount = match &*amount {
                    AmountColumns::Signed(c) => AmountColumns::DebitCredit {
                        debit: c.clone(),
                        credit: String::new(),
                    },
                    AmountColumns::DebitCredit { debit, .. } => {
                        AmountColumns::Signed(debit.clone())
                    }
                };
            }
        });
        let one = |ui: &mut Ui, name: &str, column: &mut String| {
            captioned(ui, name, |ui| {
                choose(
                    ui,
                    &format!("Column of {}", name.to_lowercase()),
                    column,
                    &columns,
                    170.0,
                );
            });
        };
        match amount {
            AmountColumns::Signed(c) => one(ui, "Amount", c),
            AmountColumns::DebitCredit { debit, credit } => {
                one(ui, "Debit", debit);
                one(ui, "Credit", credit);
            }
        }
    });
}

/// A column, or one value for the whole file.
fn source_of(ui: &mut Ui, name: &str, headers: &[String], value: &mut Input, example: &str) {
    captioned(ui, name, |ui| {
        ui.horizontal(|ui| {
            let mut column = match value {
                Input::Column(c) => Some(c.clone()),
                Input::Fixed(_) => None,
            };
            let mut options: Vec<(Option<String>, String)> =
                vec![(None, "The same for every row".into())];
            options.extend(headers.iter().map(|h| (Some(h.clone()), h.clone())));
            if choose(
                ui,
                &format!("Column of {}", name.to_lowercase()),
                &mut column,
                &options,
                170.0,
            ) {
                *value = column.map_or(Input::Fixed(String::new()), Input::Column);
            }
            if let Input::Fixed(text) = value {
                input(ui, name, text, 90.0).on_hover_text(format!("Such as {example}"));
            }
        });
    });
}
