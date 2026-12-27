//! CostCraft from the command line, and for agents over MCP.

mod mcp;
mod ops;
mod output;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use costcraft_core::*;
use costcraft_io as io;
use serde::Serialize;

use ops::{BreakdownArgs, Fail, Res, RunArgs, WithArgs, refs, run_all};

/// Works on a CostCraft file: recorded technology spend and how it becomes the cost of what
/// uses it.
///
/// Results go to stdout, diagnostics to stderr. Exit codes: 0 done, 1 refused or failed,
/// 2 wrong usage.
#[derive(Parser)]
#[command(name = "costcraft-cli", version)]
struct Cli {
    /// Exact figures as JSON instead of rounded text
    #[arg(long, global = true)]
    json: bool,
    /// Name for the journal; your user name when absent
    #[arg(long, global = true)]
    author: Option<String>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create an empty cost model, or one from a template
    New {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        /// Reporting currency as an ISO 4217 code [default: EUR, or the template's]
        #[arg(long)]
        currency: Option<String>,
        #[arg(long)]
        template: Option<PathBuf>,
    },
    /// Create a file with a synthetic company to try things on
    Sample {
        file: PathBuf,
        /// Ledger lines per month
        #[arg(long, default_value_t = 1000)]
        lines: usize,
        /// Also write source files to try an import, into this folder
        #[arg(long)]
        sources: Option<PathBuf>,
    },
    /// Settings, tiers, versions, periods and scenarios
    Info { file: PathBuf },
    /// Bring in ledger lines, metrics, cost objects or a taxonomy
    #[command(subcommand)]
    Import(Import),
    /// Propose how to read a source file, and list what the file does not settle
    Inspect {
        file: PathBuf,
        source_file: PathBuf,
        #[arg(long)]
        kind: Kind,
    },
    /// Calculate, and reconcile every tier to the ledger total
    Run {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
    },
    /// Cost of the objects of one tier
    Table {
        file: PathBuf,
        tier: Id,
        #[command(flatten)]
        run: RunArgs,
        /// Metric for the unit cost, such as users
        #[arg(long)]
        per: Option<Id>,
    },
    /// Cost that stopped before the last tier, with where and why
    Unallocated {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
    },
    /// What each allocation rule moved and could not move
    Rules {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
    },
    /// What each cost object received from each other one
    Moves {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
    },
    /// Two results side by side, such as actuals and budget
    Compare {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
        #[command(flatten)]
        with: WithArgs,
    },
    /// Cost of a tier by what you choose, such as each business unit by vendor
    ///
    /// Rows, columns and filters take: object, group, period, quarter, year, reason,
    /// dimension:ID, through:TIER, category:TAXONOMY, top-category:TAXONOMY, attribute:ID.
    /// Figures are rounded so that every column adds up, in JSON too.
    Breakdown {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
        #[command(flatten)]
        ask: BreakdownArgs,
        /// Also write it to this CSV file, with a column for each level of rows
        #[arg(long)]
        csv: Option<PathBuf>,
        /// Keep it in the file as a report with this name
        #[arg(long)]
        save: Option<String>,
    },
    /// Read, deliver or add the reports saved in the file
    #[command(subcommand)]
    Report(ReportCmd),
    /// From the cost of an object, net of what it passed to its peers, back to its ledger lines
    Trace {
        file: PathBuf,
        object: Id,
        #[command(flatten)]
        run: RunArgs,
        /// Explain only what this cost object passed on to it
        #[arg(long, conflicts_with = "arrived")]
        from: Option<Id>,
        /// Explain what arrived from the ledger or the tier before, without its peers
        #[arg(long)]
        arrived: bool,
        /// Most steps and most ledger lines to list
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Run every version and period that has ledger lines and report what does not reconcile
    Check { file: PathBuf },
    /// Apply a JSON list of commands as one change
    Apply {
        file: PathBuf,
        commands: PathBuf,
        /// Check and describe the change without saving it
        #[arg(long)]
        dry_run: bool,
    },
    /// Close a period: its lines, metrics and rates stay as they are, and so does its model
    Close {
        file: PathBuf,
        #[command(flatten)]
        at: At,
    },
    /// Reopen a closed period, which then runs through the current model
    Reopen {
        file: PathBuf,
        #[command(flatten)]
        at: At,
    },
    /// Deliver the tables of a run as a workbook or as CSV files
    Export {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
        #[command(flatten)]
        to: ExportTo,
    },
    /// Models without a client's data
    #[command(subcommand)]
    Template(Template),
    /// Review and approve changes an agent or a colleague prepared
    #[command(subcommand)]
    Proposal(ProposalCmd),
    /// Serve the model to an agent over MCP on stdin and stdout; it can only read and propose
    Mcp(mcp::McpArgs),
}

#[derive(Args)]
struct At {
    #[arg(long)]
    version: Id,
    #[arg(long)]
    period: Period,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct ExportTo {
    /// Workbook to write
    #[arg(long)]
    xlsx: Option<PathBuf>,
    /// Folder for one CSV file per table
    #[arg(long)]
    csv: Option<PathBuf>,
}

#[derive(Subcommand)]
enum ReportCmd {
    /// The saved reports, and why any of them cannot be read
    List { file: PathBuf },
    /// The figures of one report
    Show {
        file: PathBuf,
        id: Id,
        #[command(flatten)]
        run: RunArgs,
        /// Also write it to this CSV file, with a column for each level of rows
        #[arg(long)]
        csv: Option<PathBuf>,
    },
    /// Reports as one page to mail or print, or as a workbook with charts
    Deliver {
        file: PathBuf,
        #[command(flatten)]
        run: RunArgs,
        /// Only this report; repeat it for more
        #[arg(long)]
        only: Vec<Id>,
        #[command(flatten)]
        to: DeliverTo,
    },
    /// Add the usual reports that the file does not have yet
    Standard { file: PathBuf },
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct DeliverTo {
    /// Page to write
    #[arg(long)]
    html: Option<PathBuf>,
    /// Workbook to write
    #[arg(long)]
    xlsx: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Template {
    /// Save the model as a template, listing what was left out and every value still in its rules
    Export {
        file: PathBuf,
        out: PathBuf,
        /// Keep cost objects and the rules that name them
        #[arg(long)]
        keep_objects: bool,
    },
}

#[derive(Subcommand)]
enum ProposalCmd {
    /// What a proposal would change, with its effect on the figures
    Show {
        file: PathBuf,
        proposal: PathBuf,
        #[command(flatten)]
        run: RunArgs,
    },
    /// Apply a proposal as one change, recorded under both names
    Approve {
        file: PathBuf,
        proposal: PathBuf,
        /// Approve even though the document changed after the proposal was prepared
        #[arg(long)]
        stale: bool,
    },
}

#[derive(Subcommand)]
enum Import {
    /// Ledger lines
    Ledger(ImportArgs),
    /// Metric values
    Metrics(ImportArgs),
    /// Cost objects, from a CSV file headed id,name,tier,parent,pass_through,aliases
    Objects { file: PathBuf, csv: PathBuf },
    /// A taxonomy you are entitled to use, from a CSV file headed id,name,parent
    Taxonomy {
        file: PathBuf,
        csv: PathBuf,
        #[arg(long)]
        id: Id,
        #[arg(long)]
        name: String,
        #[arg(long)]
        taxonomy_version: String,
    },
}

#[derive(Args)]
struct ImportArgs {
    file: PathBuf,
    source_file: PathBuf,
    /// Where the file comes from, such as general-ledger; its profile says how to read it
    #[arg(long)]
    source: Id,
    /// How to read this source, as proposed by inspect; stored for next time
    #[arg(long)]
    profile: Option<PathBuf>,
    #[arg(long, default_value = "actuals")]
    version: Id,
    /// Refuse the file unless it adds up to exactly this
    #[arg(long, allow_negative_numbers = true)]
    control_total: Option<Decimal>,
    /// Leave out rows that cannot be read, and record them
    #[arg(long)]
    skip_unreadable: bool,
    /// Replace what this source brought into the same periods
    #[arg(long)]
    replace: bool,
    /// Check the import without saving it
    #[arg(long)]
    dry_run: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Ledger,
    Metrics,
}

impl Kind {
    fn guess(self) -> io::Guess {
        match self {
            Kind::Ledger => io::Guess::Ledger,
            Kind::Metrics => io::Guess::Metrics,
        }
    }

    fn reads(self, content: &ImportContent) -> bool {
        matches!(
            (self, content),
            (Kind::Ledger, ImportContent::Ledger { .. })
                | (Kind::Metrics, ImportContent::Metrics { .. })
        )
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Cmd::Mcp(args) = &cli.command {
        return mcp::serve(args);
    }
    match dispatch(cli) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{}", output::safe(&format!("error: {error}")));
            ExitCode::FAILURE
        }
    }
}

/// False when the answer itself is a refusal or a problem, already printed.
fn dispatch(cli: Cli) -> Res<bool> {
    let json = cli.json;
    let author = || {
        [
            cli.author.clone(),
            std::env::var("USERNAME").ok(),
            std::env::var("USER").ok(),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "unknown".into())
    };
    // Opens the file and calculates the runs asked for.
    let calculate = |file: &Path, args: &RunArgs| -> Res<(Document, Vec<Run>)> {
        let document = io::open(file)?.document;
        let runs = run_all(document.state(), args)?;
        Ok((document, runs))
    };
    match cli.command {
        Cmd::New {
            file,
            name,
            currency,
            template,
        } => {
            must_be_new(&file)?;
            let mut model = match template {
                Some(path) => io::read_template(&path)?,
                None => starter_model("Untitled", "EUR"),
            };
            if let Some(name) = name {
                model.settings.name = name;
            }
            if let Some(currency) = currency {
                model.settings.currency = currency;
            }
            let problems = model.problems();
            if !problems.is_empty() {
                return Err(Error::Invalid(problems).into());
            }
            create(json, &Document::new(model), &file, vec![])?;
        }
        Cmd::Sample {
            file,
            lines,
            sources,
        } => {
            must_be_new(&file)?;
            let document = io::sample_document(lines);
            let written = match &sources {
                Some(folder) => {
                    must_be_empty(folder)?;
                    io::write_sample_sources(folder)?
                }
                None => vec![],
            };
            create(json, &document, &file, written)?;
        }
        Cmd::Info { file } => {
            let info = ops::info(&io::open(&file)?.document);
            output::show(json, &info, output::info)?;
        }
        Cmd::Import(what) => return import(json, what, &author()),
        Cmd::Inspect {
            file,
            source_file,
            kind,
        } => {
            let document = io::open(&file)?.document;
            let source = io::read_source(&source_file)?;
            let draft = Draft::inspect(&document, &source, kind, "source")?;
            output::show(json, &draft, Draft::text)?;
        }
        Cmd::Run { file, run } => {
            let runs = calculate(&file, &run)?.1;
            let report = ops::run_report(&refs(&runs));
            output::show(json, &report, output::run)?;
            return Ok(report.reconciles);
        }
        Cmd::Table {
            file,
            tier,
            run,
            per,
        } => {
            let (document, runs) = calculate(&file, &run)?;
            let report = ops::tier_report(document.state(), &refs(&runs), &tier, per.as_deref())?;
            output::show(json, &report, output::tier)?;
        }
        Cmd::Unallocated { file, run } => {
            let runs = calculate(&file, &run)?.1;
            let report = ops::unallocated_report(&refs(&runs));
            output::show(json, &report, output::unallocated)?;
        }
        Cmd::Rules { file, run } => {
            let runs = calculate(&file, &run)?.1;
            output::show(json, &ops::rule_report(&refs(&runs)), output::rules)?;
        }
        Cmd::Moves { file, run } => {
            let runs = calculate(&file, &run)?.1;
            output::show(json, &ops::move_report(&refs(&runs)), output::moves)?;
        }
        Cmd::Compare { file, run, with } => {
            let (document, a) = calculate(&file, &run)?;
            let b = run_all(document.state(), &with.over(&run)?)?;
            let report = ops::compare_report(&refs(&a), &refs(&b));
            output::show(json, &report, output::compare)?;
        }
        Cmd::Breakdown {
            file,
            run,
            ask,
            csv,
            save,
        } => {
            let (document, runs) = calculate(&file, &run)?;
            let state = document.state();
            let mut report = ask.report(&state.model)?;
            if let Some(name) = &save {
                report.name = name.clone();
                report.id = ops::free_id(state, name);
            }
            let answer = ops::answer(state, &runs, &report)?;
            read_out(json, &answer, csv.as_deref())?;
            if save.is_some() {
                let command = Command::PutReport {
                    report,
                    position: None,
                };
                // Stdout holds the figures.
                let applied = store(&file, vec![command], &author(), false)?;
                eprintln!("{}", output::safe(applied.text().trim_end()));
            }
        }
        Cmd::Report(what) => return report(json, what, &author()),
        Cmd::Trace {
            file,
            object,
            run,
            from,
            arrived,
            limit,
        } => {
            let runs = calculate(&file, &run)?.1;
            let what = ops::Traced::new(from, arrived);
            let report = ops::trace_report(&refs(&runs), &object, what, limit)?;
            output::show(json, &report, output::trace)?;
        }
        Cmd::Check { file } => return check(json, &file),
        Cmd::Apply {
            file,
            commands,
            dry_run,
        } => {
            let commands: Vec<Command> = serde_json::from_str(&read_text(&commands)?)
                .map_err(|e| format!("{}: {e}", commands.display()))?;
            change(json, &file, commands, &author(), dry_run)?;
        }
        Cmd::Close { file, at } => {
            let (version, period) = (at.version, at.period);
            let commands = vec![Command::ClosePeriod { version, period }];
            change(json, &file, commands, &author(), false)?;
        }
        Cmd::Reopen { file, at } => {
            let (version, period) = (at.version, at.period);
            let commands = vec![Command::ReopenPeriod { version, period }];
            change(json, &file, commands, &author(), false)?;
        }
        Cmd::Export { file, run, to } => {
            let runs = calculate(&file, &run)?.1;
            let written = if let Some(path) = to.xlsx {
                must_be_new(&path)?;
                io::export_xlsx(&refs(&runs), &path)?;
                vec![path.display().to_string()]
            } else {
                let folder = to.csv.expect("clap requires one of the two");
                io::export_csv(&refs(&runs), &folder)?
            };
            show_written(json, &written)?;
        }
        Cmd::Template(Template::Export {
            file,
            out,
            keep_objects,
        }) => {
            must_be_new(&out)?;
            let document = io::open(&file)?.document;
            let (left_out, rule_values) =
                io::write_template(&document.state().model, keep_objects, &out)?;
            let report = TemplateReport {
                left_out,
                rule_values,
            };
            output::show(json, &report, |r| {
                format!(
                    "Left out:\n{}\nValues still in rules, to check before you share this:\n{}",
                    bullets(&r.left_out),
                    bullets(&r.rule_values)
                )
            })?;
        }
        Cmd::Proposal(ProposalCmd::Show {
            file,
            proposal,
            run,
        }) => {
            let document = io::open(&file)?.document;
            let proposal = io::read_proposal(&proposal)?;
            let doubt = proposal.doubt(&document);
            // What is proposed stays readable when its effect cannot be calculated.
            let (effect, refused) = match ops::effect(&document, proposal.commands.clone(), &run) {
                Ok(effect) => (Some(effect), None),
                Err(e) => (None, Some(e.to_string())),
            };
            let known = effect.is_some();
            let report = Review {
                effect,
                refused,
                doubt,
                proposal,
            };
            let text = output::proposal(&report.proposal, report.doubt.as_deref())?;
            output::show(json, &report, |r| match (&r.effect, &r.refused) {
                (Some(effect), _) => text + &output::effect(effect),
                (None, why) => format!(
                    "{text}The effect on the figures is unknown: {}\n",
                    why.as_deref().unwrap_or_default()
                ),
            })?;
            return Ok(known);
        }
        Cmd::Proposal(ProposalCmd::Approve {
            file,
            proposal,
            stale,
        }) => {
            let io::Opened {
                mut document,
                stamp,
            } = io::open(&file)?;
            let proposal = io::read_proposal(&proposal)?;
            if let Some(doubt) = proposal.doubt(&document).filter(|_| !stale) {
                return Err(format!(
                    "{doubt}; look at it again with \"proposal show\", then approve it with --stale"
                )
                .into());
            }
            let by = format!("{}, approved by {}", proposal.author, author());
            let applied = apply(&mut document, proposal.commands, &by)?;
            io::save(&document, &file, Some(&stamp))?;
            output::show(json, &applied, Applied::text)?;
        }
        Cmd::Mcp(_) => unreachable!("served before opening anything"),
    }
    Ok(true)
}

#[derive(Serialize)]
struct Review {
    proposal: io::Proposal,
    /// Why the proposal may not fit this document.
    doubt: Option<String>,
    effect: Option<ops::Effect>,
    /// Why there is no effect to show.
    refused: Option<String>,
}

#[derive(Serialize)]
struct TemplateReport {
    left_out: Vec<String>,
    rule_values: Vec<String>,
}

fn bullets(items: &[String]) -> String {
    if items.is_empty() {
        return "  nothing\n".into();
    }
    items
        .iter()
        .map(|i| format!("  - {}\n", output::one_line(i)))
        .collect()
}

fn must_be_new(path: &Path) -> Res<()> {
    if path.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", path.display()).into());
    }
    Ok(())
}

fn must_be_empty(folder: &Path) -> Res<()> {
    match folder.read_dir().map(|mut e| e.next().is_some()) {
        Ok(true) => Err(format!("{} is not empty", folder.display()).into()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", folder.display()).into())
        }
        _ => Ok(()),
    }
}

fn read_text(path: &Path) -> Res<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

fn create(json: bool, document: &Document, file: &Path, others: Vec<String>) -> Res<()> {
    io::save(document, file, None)?;
    let mut written = vec![file.display().to_string()];
    written.extend(others);
    show_written(json, &written)
}

fn show_written(json: bool, written: &[String]) -> Res<()> {
    let report = serde_json::json!({ "written": written });
    output::show(json, &report, |_| format!("Written:\n{}", bullets(written)))
}

/// A change to the document. `saved` is false after a dry run.
#[derive(Serialize)]
struct Applied {
    revision: u64,
    changes: Vec<String>,
    notices: Vec<String>,
    saved: bool,
}

impl Applied {
    fn text(&self) -> String {
        let mut out = if self.saved {
            format!("Saved as revision {}:\n", self.revision)
        } else {
            "Nothing was saved. This would be applied:\n".to_string()
        };
        out += &bullets(&self.changes);
        if !self.notices.is_empty() {
            out += &format!("Also:\n{}", bullets(&self.notices));
        }
        out
    }
}

fn apply(document: &mut Document, commands: Vec<Command>, author: &str) -> Res<Applied> {
    let changes = commands.iter().map(Command::describe).collect();
    let outcome = document.apply(commands, author, &io::now(), None)?;
    Ok(Applied {
        revision: outcome.revision,
        changes,
        notices: outcome.notices,
        saved: true,
    })
}

fn store(file: &Path, commands: Vec<Command>, author: &str, dry_run: bool) -> Res<Applied> {
    let io::Opened {
        mut document,
        stamp,
    } = io::open(file)?;
    let mut applied = apply(&mut document, commands, author)?;
    if dry_run {
        applied.saved = false;
    } else {
        io::save(&document, file, Some(&stamp))?;
    }
    Ok(applied)
}

fn change(json: bool, file: &Path, commands: Vec<Command>, author: &str, dry_run: bool) -> Res<()> {
    output::show(
        json,
        &store(file, commands, author, dry_run)?,
        Applied::text,
    )
}

fn read_out(json: bool, answer: &Answer, csv: Option<&Path>) -> Res<()> {
    if let Some(path) = csv {
        must_be_new(path)?;
        io::export_report_csv(answer, path)?;
    }
    output::show(json, &ops::figures(answer), |_| output::answer(answer))
}

fn report(json: bool, what: ReportCmd, author: &str) -> Res<bool> {
    match what {
        ReportCmd::List { file } => {
            let document = io::open(&file)?.document;
            output::show(json, &ops::reports(document.state()), |r| {
                output::reports(r)
            })?;
        }
        ReportCmd::Show { file, id, run, csv } => {
            let document = io::open(&file)?.document;
            let state = document.state();
            let report = ops::saved(state, &id)?;
            let answer = ops::answer(state, &run_all(state, &run)?, report)?;
            read_out(json, &answer, csv.as_deref())?;
        }
        ReportCmd::Deliver {
            file,
            run,
            only,
            to,
        } => {
            let document = io::open(&file)?.document;
            let state = document.state();
            let reports: Vec<&Report> = if only.is_empty() {
                state.reports.iter().collect()
            } else {
                only.iter()
                    .map(|id| ops::saved(state, id))
                    .collect::<Res<_>>()?
            };
            let runs = run_all(state, &run)?;
            let mut answers = Vec::new();
            let mut left_out = Vec::new();
            for report in reports {
                match ops::answer(state, &runs, report) {
                    Ok(answer) => answers.push(answer),
                    Err(e) => left_out.push(format!("\"{}\" was left out: {e}", report.name)),
                }
            }
            if answers.is_empty() {
                left_out.insert(0, "there are no reports to deliver".into());
                return Err(left_out.join("; ").into());
            }
            let path = to.html.as_ref().or(to.xlsx.as_ref()).expect("clap asks");
            must_be_new(path)?;
            if to.html.is_some() {
                io::export_reports_html(&refs(&runs), &answers, path)?;
            } else {
                io::export_reports_xlsx(&refs(&runs), &answers, path)?;
            }
            show_written(json, &[path.display().to_string()])?;
            for problem in &left_out {
                eprintln!("{}", output::safe(&format!("warning: {problem}")));
            }
            return Ok(left_out.is_empty());
        }
        ReportCmd::Standard { file } => {
            let document = io::open(&file)?.document;
            let state = document.state();
            let commands: Vec<Command> = standard_reports(state)
                .into_iter()
                .filter(|r| !state.reports.iter().any(|s| s.id == r.id))
                .map(|report| Command::PutReport {
                    report,
                    position: None,
                })
                .collect();
            if commands.is_empty() {
                return Err("the file already has the standard reports".into());
            }
            change(json, &file, commands, author, false)?;
        }
    }
    Ok(true)
}

/// A profile as proposed, with what the user has to settle. Saved to a file and corrected, it
/// is what `--profile` reads.
#[derive(Serialize)]
struct Draft {
    profile: ImportProfile,
    questions: Vec<String>,
    sheets: Vec<String>,
    headers: Vec<String>,
    sample: Vec<Vec<String>>,
}

impl Draft {
    fn inspect(document: &Document, file: &io::SourceFile, kind: Kind, id: &str) -> Res<Self> {
        let found = io::inspect(file, kind.guess(), &document.state().model, None)?;
        Ok(Self {
            profile: ImportProfile {
                id: id.into(),
                format: found.format,
                content: found.content,
            },
            questions: found.questions,
            sheets: found.sheets,
            headers: found.headers,
            sample: found.sample,
        })
    }

    fn text(&self) -> String {
        let sample: Vec<String> = self.sample.iter().map(|row| row.join(" | ")).collect();
        let profile = serde_json::to_string_pretty(&self.profile).unwrap_or_default();
        format!(
            "Sheets:\n{}Columns:\n{}First rows:\n{}To settle:\n{}Proposed profile:\n{profile}\n",
            bullets(&self.sheets),
            bullets(&self.headers),
            bullets(&sample),
            bullets(&self.questions),
        )
    }
}

/// Reads a bare profile, or a draft once its questions are settled.
fn read_profile(path: &Path, source: &str) -> Res<ImportProfile> {
    let read = || -> Res<ImportProfile> {
        let mut value: serde_json::Value = serde_json::from_str(&read_text(path)?)?;
        if value
            .get("questions")
            .and_then(|q| q.as_array())
            .is_some_and(|q| !q.is_empty())
        {
            return Err(
                "this proposal still has open questions; correct its profile, \
                        then empty \"questions\""
                    .into(),
            );
        }
        if let Some(profile) = value.get_mut("profile") {
            value = profile.take();
        }
        Ok(serde_json::from_value(value)?)
    };
    let mut profile = read().map_err(|e| -> Fail { format!("{}: {e}", path.display()).into() })?;
    profile.id = source.into();
    Ok(profile)
}

#[derive(Serialize)]
struct ImportReport {
    rows: usize,
    periods: Vec<Period>,
    /// Ledger: by currency. Metrics: by metric.
    totals: std::collections::BTreeMap<String, Decimal>,
    /// Values with more than twelve decimals, rounded there.
    rounded: usize,
    rejected: Vec<Reject>,
    #[serde(flatten)]
    applied: Applied,
}

impl ImportReport {
    fn text(&self) -> String {
        let periods: Vec<String> = self.periods.iter().map(Period::to_string).collect();
        let mut out = format!("{} rows for {}\n", self.rows, periods.join(", "));
        for (what, total) in &self.totals {
            out += &format!("Total {what}: {total}\n");
        }
        if self.rounded > 0 {
            out += &format!("{} values rounded to twelve decimals\n", self.rounded);
        }
        if !self.rejected.is_empty() {
            let rows: Vec<String> = self
                .rejected
                .iter()
                .map(|r| format!("row {}: {}", r.row, r.reason))
                .collect();
            out += &format!("Left out:\n{}", bullets(&rows));
        }
        out + &self.applied.text()
    }
}

fn import(json: bool, what: Import, author: &str) -> Res<bool> {
    let (args, kind) = match what {
        Import::Ledger(args) => (args, Kind::Ledger),
        Import::Metrics(args) => (args, Kind::Metrics),
        Import::Objects { file, csv } => {
            let document = io::open(&file)?.document;
            let commands = io::import_objects(&document.state().model, &io::read_source(&csv)?)?;
            change(json, &file, commands, author, false)?;
            return Ok(true);
        }
        Import::Taxonomy {
            file,
            csv,
            id,
            name,
            taxonomy_version,
        } => {
            let source = io::read_source(&csv)?;
            let command = io::import_taxonomy(&source, &id, &name, &taxonomy_version)?;
            change(json, &file, vec![command], author, false)?;
            return Ok(true);
        }
    };
    let io::Opened {
        mut document,
        stamp,
    } = io::open(&args.file)?;
    let source = io::read_source(&args.source_file)?;
    let stored = document
        .state()
        .model
        .import_profiles
        .iter()
        .find(|p| p.id == args.source)
        .cloned();
    let given = args
        .profile
        .as_ref()
        .map(|path| read_profile(path, &args.source))
        .transpose()?;
    let Some(profile) = given.or_else(|| stored.clone()) else {
        let draft = Draft::inspect(&document, &source, kind, &args.source)?;
        output::show(true, &draft, Draft::text)?;
        eprintln!(
            "error: source \"{}\" has no profile yet, so nothing was imported. Save the proposal \
             above, settle its questions, and pass it with --profile.",
            output::safe(&args.source)
        );
        return Ok(false);
    };
    if !kind.reads(&profile.content) {
        return Err(format!(
            "the profile of \"{}\" is for the other kind of import",
            args.source
        )
        .into());
    }
    let options = io::ImportOptions {
        skip_unreadable: args.skip_unreadable,
        control_total: args.control_total,
        replace: args.replace,
    };
    let imported = io::import(
        document.state(),
        &source,
        &profile,
        &args.version,
        &options,
        author,
        &io::now(),
    )?;
    let mut applied = apply(&mut document, imported.commands, author)?;
    if args.dry_run {
        applied.saved = false;
    } else {
        io::save(&document, &args.file, Some(&stamp))?;
    }
    let report = ImportReport {
        rows: imported.rows,
        periods: imported.periods,
        totals: imported.totals,
        rounded: imported.rounded,
        rejected: imported.rejected,
        applied,
    };
    output::show(json, &report, ImportReport::text)?;
    Ok(true)
}

#[derive(Serialize)]
struct Checked {
    ok: bool,
    runs: Vec<CheckedRun>,
}

#[derive(Serialize)]
struct CheckedRun {
    version: Id,
    period: Period,
    problems: Vec<String>,
}

fn check(json: bool, file: &Path) -> Res<bool> {
    let document = io::open(file)?.document;
    let state = document.state();
    let keys: std::collections::BTreeSet<(Id, Period)> = state
        .batches
        .iter()
        .filter(|b| !b.lines.is_empty())
        .map(|b| (b.version.clone(), b.period))
        .collect();
    let runs: Vec<CheckedRun> = keys
        .into_iter()
        .map(|(version, period)| {
            let key = RunKey {
                version: version.clone(),
                period,
                scenario: None,
            };
            CheckedRun {
                version,
                period,
                problems: match run(state, &key) {
                    Ok(run) => run.check(),
                    Err(error) => vec![error.to_string()],
                },
            }
        })
        .collect();
    let report = Checked {
        ok: runs.iter().all(|r| r.problems.is_empty()),
        runs,
    };
    output::show(json, &report, |r| {
        let mut out = String::new();
        for run in &r.runs {
            let state = if run.problems.is_empty() {
                "reconciles"
            } else {
                "DOES NOT RECONCILE"
            };
            out += &format!("{} {}: {state}\n", run.version, run.period);
            if !run.problems.is_empty() {
                out += &bullets(&run.problems);
            }
        }
        if r.runs.is_empty() {
            out += "The file opens. It has no ledger lines to run.\n";
        }
        out
    })?;
    Ok(report.ok)
}
