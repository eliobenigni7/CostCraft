//! The open document, what the user is looking at, and the one place where changes are applied.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use costcraft_core::*;
use costcraft_io as io;
use egui::{Key, KeyboardShortcut, Modifiers};

use crate::files::{self, Ask, Dialogs, Format, Leftover, Preferences, Recovery};
use crate::import::ImportWizard;
use crate::jobs::{Background, Memo, spawn};
use crate::pages::{self, Pages};
use crate::results::{self, Failure, Results, RunCache, Stage, View};
use crate::trace::{Behind, TracePanel};

const AUTOSAVE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Flow,
    Results,
    Reports,
    Compare,
    Unallocated,
    Ledger,
    Model,
    Rules,
    Drivers,
    Scenarios,
    Proposals,
    History,
}

impl Page {
    /// In the order of the rail: read, build, decide.
    pub const GROUPS: [&'static [Page]; 3] = [
        &[
            Page::Overview,
            Page::Flow,
            Page::Results,
            Page::Reports,
            Page::Compare,
            Page::Unallocated,
        ],
        &[Page::Ledger, Page::Model, Page::Rules, Page::Drivers],
        &[Page::Scenarios, Page::Proposals, Page::History],
    ];

    pub fn name(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Flow => "Flow",
            Page::Results => "Results",
            Page::Reports => "Reports",
            Page::Compare => "Compare",
            Page::Unallocated => "Unallocated",
            Page::Ledger => "Ledger",
            Page::Model => "Model",
            Page::Rules => "Rules",
            Page::Drivers => "Drivers",
            Page::Scenarios => "Scenarios",
            Page::Proposals => "Proposals",
            Page::History => "History",
        }
    }
}

/// What a page asks for. Everything is carried out after the frame is drawn.
pub enum Action {
    /// Goes into the active scenario, if there is one and it can hold the change.
    Apply(Vec<Command>),
    /// Always changes the document itself.
    ApplyToDocument(Vec<Command>),
    /// Applies a proposal under both names, unless the document moved on.
    Approve {
        commands: Vec<Command>,
        author: String,
        revision: u64,
        /// Put away once its changes are in.
        file: PathBuf,
    },
    Undo,
    Redo,
    Go(Page),
    Look(View),
    Trace(TraceTarget),
    /// The ledger lines behind a figure of a report.
    Behind(Box<Behind>),
    /// Opens a question on the Reports page, for these months.
    Question(Box<Report>, View),
    CloseTrace,
    EditAssignment(Id),
    EditAllocation(Id),
    NewAssignment(AssignmentRule),
    NewAllocation(AllocationRule),
    Drivers(pages::drivers::Focus),
    EditObject(Id),
    NewObject(CostObject),
    CompareWith(View, View),
    TierTable(Id),
    Rates,
    Import(crate::import::Kind),
    Ask(Ask),
    AskClosing(Id, Period),
    Refuse(String),
    New,
    Open(PathBuf),
    Sample,
    Save,
}

/// What pages see of the document.
pub struct Cx<'a> {
    pub doc: &'a Document,
    /// The state that is shown: with the active scenario laid over it.
    pub state: &'a Arc<State>,
    pub stage: Stage,
    pub view: &'a View,
    pub results: Option<&'a Arc<Results>>,
    /// False while newer figures are being calculated.
    pub fresh: bool,
    pub cache: &'a RunCache,
    pub path: Option<&'a Path>,
    pub author: &'a str,
    pub out: Vec<Action>,
}

impl Cx<'_> {
    pub fn act(&mut self, action: Action) {
        self.out.push(action);
    }

    pub fn apply(&mut self, command: Command) {
        self.act(Action::Apply(vec![command]));
    }

    pub fn trace(&mut self, target: TraceTarget) {
        self.act(Action::Trace(target));
    }

    pub fn model(&self) -> &Model {
        &self.state.model
    }

    pub fn currency(&self) -> &str {
        &self.state.model.settings.currency
    }
}

pub struct Session {
    pub doc: Document,
    /// Differs for every document opened in this window.
    id: u64,
    pub path: Option<PathBuf>,
    stamp: Option<io::Stamp>,
    /// The revisions last written to the file and to the recovery copy.
    saved: u64,
    copied: u64,
    pub view: View,
}

impl Session {
    pub fn is_dirty(&self) -> bool {
        self.doc.revision() != self.saved
    }

    pub fn stage(&self) -> Stage {
        (self.id, self.doc.revision())
    }

    pub fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.doc.state().model.settings.name.clone())
    }
}

/// What to do once the user has decided about unsaved changes.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    Nothing,
    New,
    Sample,
    Template(PathBuf),
    Open(PathBuf),
    AskOpen,
    AskTemplate,
    Quit,
}

pub enum Prompt {
    Unsaved(After),
    NewDocument {
        name: String,
        currency: String,
    },
    ChangedOnDisk,
    Closing {
        version: Id,
        period: Period,
    },
    Leftovers(Vec<Leftover>),
    /// What a template left out, and the values its rules still contain.
    Template(Vec<String>, Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Problem,
    Notice,
}

pub struct Message {
    pub tone: Tone,
    pub title: String,
    pub lines: Vec<String>,
}

enum Done {
    Opened {
        path: PathBuf,
        /// Set when a recovery copy was opened: the file it belongs to.
        restored: Option<Option<PathBuf>>,
        result: Box<Result<io::Opened, io::Error>>,
    },
    Sample(Box<Document>),
    Saved {
        path: PathBuf,
        session: u64,
        revision: u64,
        after: After,
        result: Result<io::Stamp, io::Error>,
    },
    Copied {
        session: u64,
        revision: u64,
        ok: bool,
    },
    Exported(Result<String, String>),
    Template(Result<(Vec<String>, Vec<String>), io::Error>),
    FromTemplate(Box<Result<Model, io::Error>>),
}

/// Why figures are missing.
pub struct Trouble {
    pub failure: Option<Failure>,
    /// The calculation met a defect.
    pub crashed: bool,
    pub broken_scenario: Option<String>,
}

type ResultsKey = (Stage, View);
type OverlayKey = (Stage, Option<Id>, Period);

pub struct App {
    pub session: Option<Session>,
    pub page: Page,
    pages: Pages,
    pub trace: TracePanel,
    pub import: Option<ImportWizard>,
    results: Background<ResultsKey, Result<Arc<Results>, Failure>>,
    overlay: Memo<OverlayKey, Result<Arc<State>, String>>,
    cache: RunCache,
    pub message: Option<Message>,
    pub prompt: Option<Prompt>,
    jobs: Vec<Receiver<Done>>,
    picking: Option<(Ask, After, Receiver<Option<PathBuf>>)>,
    dialogs: Dialogs,
    pub author: String,
    pub preferences: Preferences,
    recovery: Recovery,
    last_copy: Instant,
    copying: bool,
    pub saving: bool,
    pub opening: bool,
    next_id: u64,
    quitting: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, data: &Path, dialogs: Dialogs, file: Option<PathBuf>) -> Self {
        crate::theme::install(ctx);
        let preferences = Preferences::load(data);
        ctx.set_theme(preferences.theme);
        let recovery = Recovery::new(data);
        let leftovers = recovery.leftovers();
        let mut app = Self {
            session: None,
            page: Page::Overview,
            pages: Pages::default(),
            trace: TracePanel::default(),
            import: None,
            results: Background::default(),
            overlay: Memo::default(),
            cache: RunCache::default(),
            message: None,
            prompt: (!leftovers.is_empty()).then_some(Prompt::Leftovers(leftovers)),
            jobs: vec![],
            picking: None,
            dialogs,
            author: files::user_name(),
            preferences,
            recovery,
            last_copy: Instant::now(),
            copying: false,
            saving: false,
            opening: false,
            next_id: 1,
            quitting: false,
        };
        if let Some(path) = file {
            app.open_file(ctx, path, None);
        }
        app
    }

    /// The newest figures, if any were calculated.
    pub fn figures(&self) -> Option<&Results> {
        self.results.latest()?.as_ref().ok().map(|r| &**r)
    }

    /// One frame of the whole window.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.collect(&ctx);
        self.autosave(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.has_unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.prompt = Some(Prompt::Unsaved(After::Quit));
            } else {
                self.recovery.remove();
            }
        }
        let mut actions = self.shortcuts(&ctx);
        actions.extend(self.draw(ui));
        for action in actions {
            self.carry_out(&ctx, action);
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        // Out of `self` for the frame: pages read the document while the window changes.
        let mut out = match self.session.take() {
            None => pages::start::show(self, ui),
            Some(session) => {
                let out = self.draw_document(ui, &session);
                self.session = Some(session);
                out
            }
        };
        // Last, with the session back: an answer may save it or replace it.
        pages::shell::prompts(self, ui, &mut out);
        out
    }

    fn draw_document(&mut self, ui: &mut egui::Ui, session: &Session) -> Vec<Action> {
        let stage = session.stage();
        let view = &session.view;
        let base = session.doc.state();
        let overlay = self
            .overlay
            .get((stage, view.scenario.clone(), view.to), || {
                match &view.scenario {
                    None => Ok(Arc::new(base.clone())),
                    Some(id) => base
                        .with_scenario(id, view.to)
                        .map(|(state, _)| Arc::new(state))
                        .map_err(|e| e.to_string()),
                }
            })
            .clone();
        let (state, broken) = match overlay {
            Ok(state) => (state, None),
            Err(problem) => (Arc::new(base.clone()), Some(problem)),
        };

        let key: ResultsKey = (stage, view.clone());
        self.results.request(ui.ctx(), &key, || {
            let (cache, view, state) = (self.cache.clone(), view.clone(), base.clone());
            move || {
                let runs = cache.runs(stage, &state, &view)?;
                let model = runs.last().map_or(state.model.clone(), |r| r.model.clone());
                Ok(Arc::new(results::build((stage, view), runs, model)))
            }
        });
        let (current, failure) = match self.results.latest() {
            Some(Ok(results)) => (Some(results.clone()), None),
            Some(Err(failure)) => (None, Some(failure.clone())),
            None => (None, None),
        };
        let trouble = Trouble {
            failure,
            crashed: self.results.has_failed(&key),
            broken_scenario: broken,
        };
        let author = self.author.clone();
        let cache = self.cache.clone();
        let mut cx = Cx {
            doc: &session.doc,
            state: &state,
            stage,
            view,
            results: current.as_ref(),
            fresh: self.results.is_current(&key),
            cache: &cache,
            path: session.path.as_deref(),
            author: &author,
            out: vec![],
        };
        pages::shell::show(self, ui, session, &mut cx, &trouble);
        cx.out
    }

    pub(crate) fn parts(&mut self) -> (&mut Pages, &mut Option<ImportWizard>) {
        (&mut self.pages, &mut self.import)
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<Action> {
        if self.prompt.is_some() {
            return vec![];
        }
        let command = Modifiers::COMMAND;
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        let mut out = vec![];
        let mut on = |modifiers, key, action: Action| {
            if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(modifiers, key))) {
                out.push(action);
            }
        };
        // Shift first: a shortcut without it would match both.
        on(shift, Key::S, Action::Ask(Ask::SaveAs));
        on(command, Key::S, Action::Save);
        on(command, Key::N, Action::New);
        on(command, Key::O, Action::Ask(Ask::Open));
        // A text field undoes its own typing.
        if !ctx.text_edit_focused() {
            on(shift, Key::Z, Action::Redo);
            on(command, Key::Z, Action::Undo);
            on(command, Key::Y, Action::Redo);
        }
        out
    }

    pub(crate) fn carry_out(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::New => self.unless_dirty(ctx, After::New),
            Action::Sample => self.unless_dirty(ctx, After::Sample),
            Action::Open(path) => self.unless_dirty(ctx, After::Open(path)),
            Action::Ask(Ask::Open) => self.unless_dirty(ctx, After::AskOpen),
            Action::Ask(Ask::OpenTemplate) => self.unless_dirty(ctx, After::AskTemplate),
            Action::Ask(ask) => self.ask(ctx, ask, After::Nothing),
            Action::Save => self.save(ctx, After::Nothing),
            Action::Refuse(text) => self.problem("Not done", &text),
            action => self.carry_out_in_session(action),
        }
    }

    fn carry_out_in_session(&mut self, action: Action) {
        let Some(session) = &mut self.session else {
            return;
        };
        let at = io::now();
        match action {
            Action::Apply(commands) => self.apply(commands),
            Action::ApplyToDocument(commands) => {
                let result = session.doc.apply(commands, &self.author, &at, None);
                self.outcome(result, None);
            }
            Action::Approve {
                commands,
                author,
                revision,
                file,
            } => {
                let author = format!("{author}, approved by {}", self.author);
                let result = session.doc.apply(commands, &author, &at, Some(revision));
                let applied = result.is_ok();
                let document = session.path.clone();
                self.outcome(result, None);
                if applied
                    && let Err(problem) = self.pages.proposals.put_away(document.as_deref(), &file)
                {
                    self.problem("Approved, but the file stayed", &problem);
                }
            }
            Action::Undo => {
                if session.doc.undo(&self.author, &at) {
                    session.view.repair(session.doc.state());
                    self.message = None;
                }
            }
            Action::Redo => {
                if session.doc.redo(&self.author, &at) {
                    session.view.repair(session.doc.state());
                    self.message = None;
                }
            }
            Action::Look(view) => {
                session.view = view;
                session.view.repair(session.doc.state());
            }
            Action::Go(page) => self.go(page),
            Action::Trace(target) => self.trace.open(target),
            Action::Behind(cell) => self.trace.open_cell(*cell),
            Action::Question(report, view) => {
                session.view = view;
                self.pages.reports.question(session.doc.state(), *report);
                self.go(Page::Reports);
            }
            Action::CloseTrace => self.trace.close(),
            Action::EditAssignment(id) => {
                self.pages.rules.edit_assignment(id);
                self.go(Page::Rules);
            }
            Action::EditAllocation(id) => {
                self.pages.rules.edit_allocation(id);
                self.go(Page::Rules);
            }
            Action::NewAssignment(rule) => {
                self.pages.rules.new_assignment(rule);
                self.go(Page::Rules);
            }
            Action::NewAllocation(rule) => {
                self.pages.rules.new_allocation(rule);
                self.go(Page::Rules);
            }
            Action::Drivers(focus) => {
                self.pages.drivers.focus(focus);
                self.go(Page::Drivers);
            }
            Action::EditObject(id) => {
                self.pages.model.edit_object(session.doc.state(), &id);
                self.go(Page::Model);
            }
            Action::NewObject(object) => {
                self.pages.model.new_object(object);
                self.go(Page::Model);
            }
            Action::CompareWith(a, b) => {
                self.pages.compare.set(a, b);
                self.go(Page::Compare);
            }
            Action::TierTable(tier) => {
                self.pages.results.show_tier(tier);
                self.go(Page::Results);
            }
            Action::Rates => {
                self.pages.model.show_rates();
                self.go(Page::Model);
            }
            Action::Import(kind) => self.import = Some(ImportWizard::new(kind)),
            Action::AskClosing(version, period) => {
                self.prompt = Some(Prompt::Closing { version, period });
            }
            Action::New
            | Action::Sample
            | Action::Open(_)
            | Action::Ask(_)
            | Action::Save
            | Action::Refuse(_) => unreachable!("handled without a session"),
        }
    }

    pub(crate) fn go(&mut self, page: Page) {
        self.page = page;
        self.import = None;
    }

    /// The only way a page changes the model or the drivers.
    fn apply(&mut self, commands: Vec<Command>) {
        let session = self.session.as_mut().expect("checked by the caller");
        let at = io::now();
        let Some(id) = &session.view.scenario else {
            let result = session.doc.apply(commands, &self.author, &at, None);
            return self.outcome(result, None);
        };
        if !commands
            .iter()
            .all(|c| c.allowed_in_scenario(&session.view.version))
        {
            let note = "This changed the file itself: a scenario cannot hold it.";
            let result = session.doc.apply(commands, &self.author, &at, None);
            return self.outcome(result, Some(note));
        }
        let mut trial = session.doc.state().clone();
        let scenario = trial
            .scenarios
            .iter_mut()
            .find(|s| s.id == *id)
            .expect("the view is repaired after every change");
        scenario
            .changes
            .extend(commands.into_iter().map(Change::Command));
        let scenario = scenario.clone();
        // The document checks what a scenario may hold, not what it leads to.
        if let Err(error) = trial.with_scenario(id, session.view.to) {
            return self.outcome(Err(error), None);
        }
        let result = session.doc.apply(
            vec![Command::PutScenario { scenario }],
            &self.author,
            &at,
            None,
        );
        self.outcome(result, None);
    }

    fn outcome(&mut self, result: Result<Outcome, Error>, note: Option<&str>) {
        if let Some(session) = &mut self.session {
            session.view.repair(session.doc.state());
        }
        match result {
            Err(error) => self.problem("Not applied", &error.to_string()),
            Ok(outcome) => {
                let lines: Vec<String> = note
                    .map(str::to_string)
                    .into_iter()
                    .chain(outcome.notices)
                    .collect();
                self.message = (!lines.is_empty()).then(|| Message {
                    tone: Tone::Notice,
                    title: "Applied".into(),
                    lines,
                });
            }
        }
    }

    pub(crate) fn problem(&mut self, title: &str, text: &str) {
        self.message = Some(Message {
            tone: Tone::Problem,
            title: title.into(),
            lines: text.lines().map(str::to_string).collect(),
        });
    }

    fn notice(&mut self, title: &str, lines: Vec<String>) {
        self.message = Some(Message {
            tone: Tone::Notice,
            title: title.into(),
            lines,
        });
    }

    // ---- files ---------------------------------------------------------------------------------

    fn unless_dirty(&mut self, ctx: &egui::Context, after: After) {
        if self.has_unsaved() {
            self.prompt = Some(Prompt::Unsaved(after));
        } else {
            self.proceed(ctx, after);
        }
    }

    /// Whether closing would lose anything, edits in a form included.
    fn has_unsaved(&self) -> bool {
        self.session.as_ref().is_some_and(Session::is_dirty) || self.pending() > 0
    }

    pub(crate) fn pending(&self) -> usize {
        self.pages.pending()
    }

    pub(crate) fn proceed(&mut self, ctx: &egui::Context, after: After) {
        match after {
            After::Nothing => {}
            After::New => {
                self.prompt = Some(Prompt::NewDocument {
                    name: String::new(),
                    currency: "EUR".into(),
                });
            }
            After::Sample => {
                self.opening = true;
                self.job(ctx, || Done::Sample(Box::new(io::sample_document(4_000))));
            }
            After::Open(path) => self.open_file(ctx, path, None),
            After::Template(path) => {
                self.opening = true;
                self.job(ctx, move || {
                    Done::FromTemplate(Box::new(io::read_template(&path)))
                });
            }
            After::AskOpen => self.ask(ctx, Ask::Open, After::Nothing),
            After::AskTemplate => self.ask(ctx, Ask::OpenTemplate, After::Nothing),
            After::Quit => {
                self.quitting = true;
                self.recovery.remove();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub(crate) fn start(&mut self, doc: Document, path: Option<PathBuf>, stamp: Option<io::Stamp>) {
        self.recovery.remove();
        let id = self.next_id;
        self.next_id += 1;
        self.session = Some(Session {
            view: View::start(doc.state()),
            id,
            path,
            stamp,
            saved: doc.revision(),
            copied: doc.revision(),
            doc,
        });
        self.page = if self.is_empty() {
            Page::Ledger
        } else {
            Page::Overview
        };
        self.pages = Pages::default();
        self.trace = TracePanel::default();
        self.import = None;
        self.results.clear();
        self.message = None;
    }

    fn is_empty(&self) -> bool {
        self.session
            .as_ref()
            .is_none_or(|s| s.doc.state().batches.is_empty())
    }

    pub(crate) fn open_file(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        restored: Option<Option<PathBuf>>,
    ) {
        self.opening = true;
        self.job(ctx, move || Done::Opened {
            result: Box::new(io::open(&path)),
            restored,
            path,
        });
    }

    fn job(&mut self, ctx: &egui::Context, work: impl FnOnce() -> Done + Send + 'static) {
        self.jobs.push(spawn(ctx, work));
    }

    pub(crate) fn ask(&mut self, ctx: &egui::Context, ask: Ask, after: After) {
        if self.picking.is_none() {
            let name = self
                .session
                .as_ref()
                .map_or("Untitled".into(), Session::name);
            let answer = self.dialogs.ask(ctx, &ask, &name);
            self.picking = Some((ask, after, answer));
        }
    }

    pub(crate) fn save(&mut self, ctx: &egui::Context, after: After) {
        match self.session.as_ref().map(|s| s.path.clone()) {
            None => {}
            Some(None) => self.ask(ctx, Ask::SaveAs, after),
            Some(Some(path)) => self.write(ctx, path, true, after),
        }
    }

    fn write(&mut self, ctx: &egui::Context, path: PathBuf, same_file: bool, after: After) {
        let Some(session) = &self.session else { return };
        let doc = session.doc.clone();
        let expected = session.stamp.clone().filter(|_| same_file);
        let id = session.id;
        self.saving = true;
        self.job(ctx, move || Done::Saved {
            session: id,
            revision: doc.revision(),
            after,
            result: io::save(&doc, &path, expected.as_ref()),
            path,
        });
    }

    fn picked(&mut self, ctx: &egui::Context, ask: Ask, after: After, path: PathBuf) {
        match ask {
            Ask::Open => self.open_file(ctx, path, None),
            Ask::OpenTemplate => self.proceed(ctx, After::Template(path)),
            Ask::SaveAs => {
                let path = if path.extension().is_none() {
                    path.with_extension("costcraft")
                } else {
                    path
                };
                self.write(ctx, path, false, after);
            }
            Ask::Source => {
                if let (Some(import), Some(session)) = (&mut self.import, &self.session) {
                    import.read(ctx, path, session.doc.state().model.clone());
                }
            }
            Ask::Proposal => {
                self.pages.proposals.open(path);
                self.go(Page::Proposals);
            }
            Ask::SaveTemplate => {
                if let Some(session) = &self.session {
                    let model = session.doc.state().model.clone();
                    self.job(ctx, move || {
                        Done::Template(io::write_template(&model, false, &path))
                    });
                }
            }
            Ask::Deliver(format, reports) => self.deliver(ctx, format, reports, path),
            Ask::ExportXlsx | Ask::ExportCsv => {
                let Some(Ok(results)) = self.results.latest() else {
                    return self.problem("Not exported", "There are no figures to export yet.");
                };
                let results = results.clone();
                self.job(ctx, move || {
                    let runs: Vec<&Run> = results.runs.iter().map(|r| &**r).collect();
                    let done = if ask == Ask::ExportXlsx {
                        io::export_xlsx(&runs, &path).map(|()| path.display().to_string())
                    } else {
                        io::export_csv(&runs, &path)
                            .map(|files| format!("{} files in {}", files.len(), path.display()))
                    };
                    Done::Exported(done.map_err(|e| e.to_string()))
                });
            }
        }
    }

    fn deliver(
        &mut self,
        ctx: &egui::Context,
        format: Format,
        reports: Vec<Report>,
        path: PathBuf,
    ) {
        let Some(session) = &self.session else { return };
        let (cache, state) = (self.cache.clone(), session.doc.state().clone());
        let (stage, view) = (session.stage(), session.view.clone());
        self.job(ctx, move || {
            let work = || {
                let mut answers = vec![];
                let mut lines = vec![path.display().to_string()];
                for report in &reports {
                    match cache.answer(stage, &state, &view, report) {
                        Ok(answer) => answers.push(answer),
                        Err(problem) => {
                            lines.push(format!("Left out: {}, because {problem}", report.name));
                        }
                    }
                }
                if answers.is_empty() {
                    lines[0] = "None of these reports can be read.".into();
                    return Err(lines.join("\n"));
                }
                let sides = cache.sides(stage, &state, &view, None)?;
                let runs = results::refs(&sides.runs);
                match format {
                    Format::Html => io::export_reports_html(&runs, &answers, &path),
                    Format::Xlsx => io::export_reports_xlsx(&runs, &answers, &path),
                    Format::Csv => io::export_report_csv(&answers[0], &path),
                }
                .map(|()| lines.join("\n"))
                .map_err(|e| e.to_string())
            };
            Done::Exported(work())
        });
    }

    /// Takes in what background work has finished.
    fn collect(&mut self, ctx: &egui::Context) {
        if let Some((ask, after, answer)) = self.picking.take() {
            match answer.try_recv() {
                Ok(Some(path)) => self.picked(ctx, ask, after, path),
                Ok(None) | Err(TryRecvError::Disconnected) => {}
                Err(TryRecvError::Empty) => self.picking = Some((ask, after, answer)),
            }
        }
        let mut waiting = vec![];
        for job in std::mem::take(&mut self.jobs) {
            match job.try_recv() {
                Ok(done) => self.finish(ctx, done),
                Err(TryRecvError::Empty) => waiting.push(job),
                Err(TryRecvError::Disconnected) => {
                    (self.opening, self.saving, self.copying) = (false, false, false);
                    self.problem(
                        "Stopped",
                        "CostCraft met an internal error. Nothing was changed; the open document \
                         is as it was.",
                    );
                }
            }
        }
        self.jobs.extend(waiting);
    }

    fn finish(&mut self, ctx: &egui::Context, done: Done) {
        match done {
            Done::Opened {
                path,
                restored,
                result,
            } => {
                self.opening = false;
                match (*result, restored) {
                    (Err(error), _) => self.problem("Not opened", &error.to_string()),
                    (Ok(opened), None) => {
                        self.preferences.opened(&path);
                        self.start(opened.document, Some(path), Some(opened.stamp));
                    }
                    (Ok(opened), Some(original)) => {
                        self.start(opened.document, None, None);
                        let session = self.session.as_mut().expect("just started");
                        // Not yet in any file of the user's.
                        session.saved = u64::MAX;
                        if !self.recovery.adopt(&path, original.as_deref()) {
                            session.copied = u64::MAX;
                        }
                        let kept = original.map_or("It was never saved.".into(), |p| {
                            format!("The file on disk is unchanged: {}", p.display())
                        });
                        self.notice(
                            "Unsaved work restored",
                            vec![format!("{kept} Save this copy to keep it.")],
                        );
                    }
                }
            }
            Done::Sample(document) => {
                self.opening = false;
                self.start(*document, None, None);
            }
            Done::FromTemplate(result) => {
                self.opening = false;
                match *result {
                    Err(error) => self.problem("Not opened", &error.to_string()),
                    Ok(model) => {
                        let problems = model.problems();
                        if problems.is_empty() {
                            self.start(Document::new(model), None, None);
                        } else {
                            self.problem("Not opened", &problems.join("\n"));
                        }
                    }
                }
            }
            Done::Saved {
                path,
                session: id,
                revision,
                after,
                result,
            } => {
                self.saving = false;
                match result {
                    Err(io::Error::ChangedOnDisk(_)) => self.prompt = Some(Prompt::ChangedOnDisk),
                    Err(error) => self.problem("Not saved", &error.to_string()),
                    Ok(stamp) => {
                        self.preferences.opened(&path);
                        let pending = self.pages.pending();
                        if let Some(session) = self.session.as_mut().filter(|s| s.id == id) {
                            session.path = Some(path);
                            session.stamp = Some(stamp);
                            session.saved = revision;
                            if !session.is_dirty() {
                                self.recovery.remove();
                                session.copied = revision;
                            }
                        }
                        self.message = None;
                        if pending > 0 {
                            self.notice(
                                "Saved",
                                vec![
                                    "Edits you have not applied yet are not in the file: look for \
                                     “edited” in Rules, Model and Reports."
                                        .into(),
                                ],
                            );
                        }
                        // Something may have changed while the file was being written.
                        let changed = self.session.as_ref().is_some_and(Session::is_dirty);
                        if changed && after != After::Nothing {
                            self.prompt = Some(Prompt::Unsaved(after));
                        } else {
                            self.proceed(ctx, after);
                        }
                    }
                }
            }
            Done::Copied {
                session: id,
                revision,
                ok,
            } => {
                self.copying = false;
                if let Some(session) = self.session.as_mut().filter(|s| s.id == id) {
                    if ok {
                        session.copied = revision;
                    }
                    if !session.is_dirty() {
                        self.recovery.remove();
                    }
                } else {
                    self.recovery.remove();
                }
            }
            Done::Exported(Ok(what)) => {
                self.notice("Exported", what.lines().map(str::to_string).collect())
            }
            Done::Exported(Err(error)) => self.problem("Not exported", &error),
            Done::Template(Ok((dropped, values))) => {
                self.prompt = Some(Prompt::Template(dropped, values));
            }
            Done::Template(Err(error)) => self.problem("Not saved", &error.to_string()),
        }
    }

    /// Writes unsaved work to the recovery folder once a minute.
    fn autosave(&mut self, ctx: &egui::Context) {
        let Some(session) = &self.session else { return };
        if self.copying || !session.is_dirty() || session.copied == session.doc.revision() {
            return;
        }
        let since = self.last_copy.elapsed();
        if since < AUTOSAVE {
            ctx.request_repaint_after(AUTOSAVE - since);
            return;
        }
        self.copy_now(ctx);
    }

    /// Writes the recovery copy at once.
    pub fn copy_now(&mut self, ctx: &egui::Context) {
        let Some(session) = &self.session else { return };
        self.last_copy = Instant::now();
        self.copying = true;
        let (doc, id) = (session.doc.clone(), session.id);
        let copy = self.recovery.copy();
        self.recovery.note(session.path.as_deref());
        self.job(ctx, move || Done::Copied {
            session: id,
            revision: doc.revision(),
            ok: io::save(&doc, &copy, None).is_ok(),
        });
    }

    pub(crate) fn save_as(&mut self, ctx: &egui::Context) {
        self.ask(ctx, Ask::SaveAs, After::Nothing);
    }

    pub(crate) fn set_theme(&mut self, ctx: &egui::Context, theme: egui::ThemePreference) {
        self.preferences.theme = theme;
        self.preferences.save();
        ctx.set_theme(theme);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}
