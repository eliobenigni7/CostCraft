//! An MCP server over stdio: one JSON-RPC message per line, answered in order.
//!
//! An agent reads documents under one folder and writes proposals into another. It never
//! changes a document (ADR 0010).

use std::io::{BufRead, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use costcraft_core::*;
use costcraft_io as io;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::ops::{self, BreakdownArgs, Fail, Res, RunArgs, WithArgs, refs, run_all};
use crate::output::safe;

/// Newest first. 2025-03-26 is missing because it obliges servers to accept batches.
const PROTOCOLS: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];
const MAX_MESSAGE: usize = 16 * 1024 * 1024;
const MAX_LIMIT: usize = 10_000;

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

const WITHHELD: &str = "Ledger lines and their values are withheld. The user can allow them by \
                        starting this server with --share-ledger-lines.";

const INSTRUCTIONS: &str = "CostCraft allocates recorded technology spend through tiers of cost \
    objects. Start with describe_model. Every figure comes from the engine: quote it, do not \
    calculate your own. Amounts are exact decimals written as strings, in the reporting \
    currency. You cannot change a document: check an idea with preview_changes, then write it \
    with propose_changes for the user to approve. Say in `unsure` what you could not settle.";

#[derive(clap::Args)]
pub struct McpArgs {
    /// The only folder documents are read from
    #[arg(long)]
    automation_read_root: PathBuf,
    /// The only folder proposals are written to
    #[arg(long)]
    automation_write_root: PathBuf,
    /// Let the agent see ledger lines and their values, which may leave this computer with it
    #[arg(long)]
    share_ledger_lines: bool,
}

struct Server {
    read: Root,
    write: PathBuf,
    share: bool,
    client: String,
}

struct Root {
    canonical: PathBuf,
    /// Ways an absolute path into the root may start.
    spellings: Vec<PathBuf>,
}

pub fn serve(args: &McpArgs) -> ExitCode {
    let (read, write) = match (
        Root::new(&args.automation_read_root),
        Root::new(&args.automation_write_root),
    ) {
        (Ok(read), Ok(write)) => (read, write.canonical),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let mut server = Server {
        read,
        write,
        share: args.share_ledger_lines,
        client: "agent".into(),
    };
    match server.run(std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

impl Root {
    fn new(given: &Path) -> Res<Self> {
        let not_a_folder =
            |e: &dyn std::fmt::Display| format!("root {} is not usable: {e}", given.display());
        let canonical = given.canonicalize().map_err(|e| not_a_folder(&e))?;
        if !canonical.is_dir() {
            return Err(not_a_folder(&"it is not a folder").into());
        }
        let mut spellings = vec![std::path::absolute(given)?, canonical.clone()];
        // Windows writes canonical paths as \\?\C:\folder, which nobody types.
        if let Some(plain) = canonical.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
            spellings.push(plain.into());
        }
        Ok(Self {
            canonical,
            spellings,
        })
    }

    /// A document inside the root, with links resolved.
    fn document(&self, given: &str) -> Res<PathBuf> {
        let path = self
            .spellings
            .iter()
            .find_map(|root| Path::new(given).strip_prefix(root).ok())
            .unwrap_or(Path::new(given));
        // Judged as text first: merely looking up a network path or a device already contacts it.
        let plain = path.components().all(|part| match part {
            Component::Normal(name) => name.to_str().is_some_and(is_plain_name),
            Component::CurDir => true,
            _ => false,
        });
        if !plain {
            return Err("the path is not inside the read root".into());
        }
        let is_document = |p: &Path| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("costcraft"))
        };
        self.canonical
            .join(path)
            .canonicalize()
            .ok()
            .filter(|p| p.starts_with(&self.canonical) && is_document(p) && p.is_file())
            .ok_or_else(|| "there is no such .costcraft file inside the read root".into())
    }
}

/// False for what Windows reads as something else: devices, streams, trimmed names.
fn is_plain_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let stem = stem.to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|device| {
        stem.strip_prefix(device).is_some_and(|n| {
            n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))
        })
    });
    let device = numbered
        || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"].contains(&stem.as_str());
    !device && !name.ends_with(['.', ' ']) && !name.contains(|c: char| c == ':' || c.is_control())
}

/// One line without its end, or `Err` for one that is too long, which is skipped.
fn read_message(input: &mut impl BufRead) -> std::io::Result<Option<Result<Vec<u8>, ()>>> {
    let mut line = Vec::new();
    let limit = MAX_MESSAGE as u64 + 1;
    if input.by_ref().take(limit).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') || line.len() <= MAX_MESSAGE {
        return Ok(Some(Ok(line)));
    }
    loop {
        let buffer = input.fill_buf()?;
        let (used, done) = match buffer.iter().position(|b| *b == b'\n') {
            Some(at) => (at + 1, true),
            None => (buffer.len(), buffer.is_empty()),
        };
        input.consume(used);
        if done {
            return Ok(Some(Err(())));
        }
    }
}

fn failure(id: &Value, code: i32, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

/// A request that cannot be carried out as a message, as opposed to a tool that says no.
struct Refused(i32, String);

impl Server {
    fn run(&mut self, mut input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
        while let Some(message) = read_message(&mut input)? {
            let answer = match message {
                Ok(line) if line.trim_ascii().is_empty() => None,
                Ok(line) => self.answer(&line),
                Err(()) => Some(failure(
                    &Value::Null,
                    INVALID_REQUEST,
                    format!("a message is at most {MAX_MESSAGE} bytes"),
                )),
            };
            if let Some(answer) = answer {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    fn answer(&mut self, line: &[u8]) -> Option<Value> {
        let message: Value = match serde_json::from_slice(line) {
            Ok(message) => message,
            Err(e) => return Some(failure(&Value::Null, PARSE_ERROR, format!("not JSON: {e}"))),
        };
        // Answers to requests: this server sends none.
        if message.get("method").is_none()
            && (message.get("result").is_some() || message.get("error").is_some())
        {
            return None;
        }
        let id = message.get("id");
        let id_fits = id.is_none_or(|id| id.is_string() || id.is_number());
        let version_fits = message.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
        let Some(method) = message
            .get("method")
            .and_then(Value::as_str)
            .filter(|_| id_fits && version_fits)
        else {
            let id = id.filter(|_| id_fits).unwrap_or(&Value::Null);
            return Some(failure(
                id,
                INVALID_REQUEST,
                "not a JSON-RPC 2.0 request with a method and a string or number id",
            ));
        };
        // A notification gets no answer, whatever it says.
        let id = id?;
        let empty = Map::new();
        let result = match message.get("params") {
            None => self.request(method, &empty),
            Some(Value::Object(params)) => self.request(method, params),
            Some(_) => Err(Refused(INVALID_PARAMS, "params is not an object".into())),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(Refused(code, message)) => failure(id, code, message),
        })
    }

    fn request(&mut self, method: &str, params: &Map<String, Value>) -> Result<Value, Refused> {
        let text = |key: &str| {
            params
                .get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| Refused(INVALID_PARAMS, format!("{key} is missing or not text")))
        };
        match method {
            "initialize" => {
                let asked = text("protocolVersion")?;
                let version = PROTOCOLS.iter().find(|p| **p == asked);
                if let Some(name) = params
                    .get("clientInfo")
                    .and_then(|c| c.get("name"))
                    .and_then(Value::as_str)
                {
                    self.client = safe(name).chars().take(80).collect();
                }
                Ok(json!({
                    "protocolVersion": version.unwrap_or(&PROTOCOLS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "costcraft",
                        "title": "CostCraft",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let name = text("name")?;
                let tools = tools();
                let tool = tools
                    .iter()
                    .find(|t| t["name"] == name)
                    .ok_or_else(|| Refused(INVALID_PARAMS, format!("unknown tool \"{name}\"")))?;
                let arguments = match params.get("arguments") {
                    None => Map::new(),
                    Some(Value::Object(arguments)) => arguments.clone(),
                    Some(_) => {
                        return Err(Refused(INVALID_PARAMS, "arguments is not an object".into()));
                    }
                };
                // What is wrong with the arguments goes back as a tool result, as the protocol
                // asks, so that the agent sees it and can correct itself.
                let (text, failed) = match self.call(name, &tool["inputSchema"], arguments) {
                    Ok(report) => (report.to_string(), false),
                    Err(error) => (error.to_string(), true),
                };
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": failed }))
            }
            _ => Err(Refused(
                METHOD_NOT_FOUND,
                format!("unknown method \"{method}\""),
            )),
        }
    }

    /// Clears ledger values from warnings unless the user allowed them.
    fn withhold(&self, warnings: &mut [ops::WarningRow]) {
        if !self.share {
            for w in warnings.iter_mut().filter(|w| names_a_value(w.reason)) {
                w.detail.clear();
            }
        }
    }

    fn call(&self, tool: &str, schema: &Value, arguments: Map<String, Value>) -> Res<Value> {
        let known = &schema["properties"];
        if let Some(name) = arguments.keys().find(|k| known.get(k).is_none()) {
            return Err(format!("{tool} has no argument \"{name}\"").into());
        }
        match tool {
            "describe_model" => self.describe_model(arguments),
            "run_model" => {
                let (on, _, runs) = self.calculate::<Nothing>(arguments)?;
                let mut report = ops::run_report(&refs(&runs));
                self.withhold(&mut report.warnings);
                cut(&report, "warnings", on.limit)
            }
            "tier_table" => {
                #[derive(Deserialize)]
                struct Tier {
                    tier: Id,
                    per: Option<Id>,
                }
                let (on, document, runs) = self.calculate::<Tier>(arguments)?;
                let (tier, per) = (&on.more.tier, on.more.per.as_deref());
                let report = ops::tier_report(document.state(), &refs(&runs), tier, per)?;
                cut(&report, "objects", on.limit)
            }
            "unallocated" => {
                let (on, _, runs) = self.calculate::<Nothing>(arguments)?;
                let mut report = ops::unallocated_report(&refs(&runs));
                if self.share {
                    return cut(&report, "rows", on.limit);
                }
                report.rows = without_values(report.rows);
                let mut report = cut(&report, "rows", on.limit)?;
                report["withheld"] = WITHHELD.into();
                Ok(report)
            }
            "rule_table" => {
                let (on, _, runs) = self.calculate::<Nothing>(arguments)?;
                cut(&ops::rule_report(&refs(&runs)), "rules", on.limit)
            }
            "trace_figure" => {
                #[derive(Deserialize)]
                struct Figure {
                    object: Id,
                    from: Option<Id>,
                    #[serde(default)]
                    arrived: bool,
                }
                let (on, _, runs) = self.calculate::<Figure>(arguments)?;
                let what = ops::Traced::new(on.more.from, on.more.arrived);
                let mut report =
                    ops::trace_report(&refs(&runs), &on.more.object, what, on.limit.0)?;
                self.withhold(&mut report.warnings);
                let truncated = report.steps_total > report.steps.len()
                    || report.lines_total > report.lines.len();
                let mut report = serde_json::to_value(report)?;
                report["truncated"] = truncated.into();
                if !self.share {
                    report["lines"] = json!([]);
                    report["withheld"] = WITHHELD.into();
                }
                Ok(report)
            }
            "compare_runs" => {
                let (on, document, a) = self.calculate::<WithArgs>(arguments)?;
                let b = run_all(document.state(), &on.more.over(&on.run)?)?;
                cut(&ops::compare_report(&refs(&a), &refs(&b)), "rows", on.limit)
            }
            "breakdown" => {
                let (on, document, runs) = self.calculate::<BreakdownArgs>(arguments)?;
                let report = on.more.report(&document.state().model)?;
                self.answer_report(&document, &runs, &report, on.limit)
            }
            "read_report" => {
                #[derive(Deserialize)]
                struct Saved {
                    report: Id,
                }
                let (on, document, runs) = self.calculate::<Saved>(arguments)?;
                let report = ops::saved(document.state(), &on.more.report)?;
                self.answer_report(&document, &runs, report, on.limit)
            }
            "ledger_values" => {
                #[derive(Deserialize)]
                struct Values {
                    dimension: Id,
                    #[serde(default = "no_match")]
                    reason: Reason,
                }
                fn no_match() -> Reason {
                    Reason::NoMatch
                }
                if !self.share {
                    return Err(WITHHELD.into());
                }
                let (on, _, runs) = self.calculate::<Values>(arguments)?;
                let report = ops::ledger_values(&refs(&runs), &on.more.dimension, on.more.reason)?;
                cut(&report, "values", on.limit)
            }
            "preview_changes" => {
                #[derive(Deserialize)]
                struct Preview {
                    commands: Vec<Command>,
                }
                let on: On<Preview> = read(arguments)?;
                let document = self.open(&on.path)?;
                let effect = ops::effect(&document, on.more.commands, &on.run)?;
                cut(&effect, "rows", on.limit)
            }
            "propose_changes" => self.propose_changes(arguments),
            _ => unreachable!("every listed tool is handled"),
        }
    }

    fn answer_report(
        &self,
        document: &Document,
        runs: &[Run],
        report: &Report,
        limit: Limit,
    ) -> Res<Value> {
        // Filters count too: an answer that is not empty would confirm a guessed value.
        if !self.share && report.analysis.axes().any(Axis::reads_lines) {
            return Err(WITHHELD.into());
        }
        let answer = ops::answer(document.state(), runs, report)?;
        cut(&ops::figures(&answer), "rows", limit)
    }

    fn open(&self, path: &str) -> Res<Document> {
        Ok(io::open(&self.read.document(path)?)?.document)
    }

    fn calculate<T: DeserializeOwned>(
        &self,
        arguments: Map<String, Value>,
    ) -> Res<(On<T>, Document, Vec<Run>)> {
        let on: On<T> = read(arguments)?;
        let document = self.open(&on.path)?;
        let runs = run_all(document.state(), &on.run)?;
        Ok((on, document, runs))
    }

    fn describe_model(&self, arguments: Map<String, Value>) -> Res<Value> {
        #[derive(Deserialize)]
        struct Describe {
            path: String,
            tier: Option<Id>,
            #[serde(default)]
            limit: Limit,
        }
        let ask: Describe = read(arguments)?;
        let document = self.open(&ask.path)?;
        let model = &document.state().model;
        if let Some(tier) = ask.tier.as_ref().filter(|t| model.tier_index(t).is_none()) {
            return Err(format!("tier \"{tier}\" does not exist").into());
        }
        let mut info = ops::info(&document);
        if !self.share {
            // Files are often named after the client.
            info.imports.iter_mut().for_each(|i| i.file.clear());
        }
        let mut report = serde_json::to_value(info)?;
        report["dimensions"] = serde_json::to_value(&model.dimensions)?;
        report["metrics"] = serde_json::to_value(&model.metrics)?;
        report["assignment_rules"] = serde_json::to_value(&model.assignment_rules)?;
        report["allocation_rules"] = serde_json::to_value(&model.allocation_rules)?;
        report["taxonomies"] = model
            .taxonomies
            .iter()
            .map(|t| {
                json!({ "id": t.id, "name": t.name, "version": t.version,
                        "categories": t.categories.len() })
            })
            .collect();
        let mut reports = ops::reports(document.state());
        if !self.share {
            for filter in reports
                .iter_mut()
                .flat_map(|r| &mut r.report.analysis.filters)
            {
                if filter.axis.reads_lines() && !filter.keys.is_empty() {
                    filter.keys.clear();
                    report["withheld"] = WITHHELD.into();
                }
            }
        }
        report["reports"] = serde_json::to_value(reports)?;
        let objects: Vec<&CostObject> = model
            .objects
            .values()
            .filter(|o| ask.tier.as_ref().is_none_or(|t| o.tier == *t))
            .collect();
        report["cost_objects"] = serde_json::to_value(objects)?;
        cut(&report, "cost_objects", ask.limit)
    }

    fn propose_changes(&self, arguments: Map<String, Value>) -> Res<Value> {
        #[derive(Deserialize)]
        struct Propose {
            path: String,
            title: String,
            reason: String,
            commands: Vec<Command>,
            #[serde(default)]
            evidence: Vec<String>,
            #[serde(default)]
            unsure: Vec<String>,
        }
        let ask: Propose = read(arguments)?;
        if ask.title.trim().is_empty() || ask.reason.trim().is_empty() || ask.commands.is_empty() {
            return Err("a proposal needs a title, a reason and at least one command".into());
        }
        let document = self.open(&ask.path)?;
        let changes: Vec<String> = ask.commands.iter().map(Command::describe).collect();
        let outcome = document.clone().apply(ask.commands.clone(), "", "", None)?;
        let proposal = io::Proposal {
            title: ask.title,
            // Not for the agent to choose: the journal must not name a person who was not there.
            author: format!("{} over MCP", self.client),
            reason: ask.reason,
            evidence: ask.evidence,
            unsure: ask.unsure,
            revision: document.revision(),
            model: document.state().model.settings.name.clone(),
            commands: ask.commands,
        };
        let name = self.free_name(&proposal.title)?;
        io::write_proposal(&proposal, &self.write.join(&name))?;
        Ok(json!({
            "written": name,
            "prepared_on_revision": proposal.revision,
            "changes": changes,
            "notices": outcome.notices,
            "next": "The document is unchanged. The user reviews the proposal in CostCraft, or \
                     with: costcraft-cli proposal show <document> <proposal> --period <period>",
        }))
    }

    fn free_name(&self, title: &str) -> Res<String> {
        let words: Vec<String> = title
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        let mut slug = format!("proposal-{}", words.join("-"));
        slug.truncate(60);
        let slug = slug.trim_end_matches('-');
        std::iter::once(format!("{slug}.json"))
            .chain((2..1000).map(|n| format!("{slug}-{n}.json")))
            .find(|name| self.write.join(name).symlink_metadata().is_err())
            .ok_or_else(|| "there are too many proposals with this title".into())
    }
}

/// Arguments of the tools that run the model.
#[derive(Deserialize)]
struct On<T> {
    path: String,
    #[serde(default)]
    limit: Limit,
    #[serde(flatten)]
    run: RunArgs,
    #[serde(flatten)]
    more: T,
}

#[derive(Deserialize)]
struct Nothing {}

#[derive(Clone, Copy, Deserialize)]
#[serde(try_from = "usize")]
struct Limit(usize);

impl Default for Limit {
    fn default() -> Self {
        Self(100)
    }
}

impl TryFrom<usize> for Limit {
    type Error = String;

    fn try_from(limit: usize) -> Result<Self, String> {
        (1..=MAX_LIMIT)
            .contains(&limit)
            .then_some(Self(limit))
            .ok_or_else(|| format!("limit goes from 1 to {MAX_LIMIT}"))
    }
}

fn read<T: DeserializeOwned>(arguments: Map<String, Value>) -> Res<T> {
    serde_json::from_value(Value::Object(arguments))
        .map_err(|e| -> Fail { format!("arguments: {e}").into() })
}

/// The report with a list cut to a limit, saying how long it was.
fn cut(report: &impl serde::Serialize, list: &str, limit: Limit) -> Res<Value> {
    let mut report = serde_json::to_value(report)?;
    let rows = report[list].as_array_mut().expect("a list");
    let total = rows.len();
    rows.truncate(limit.0);
    report[format!("{list}_total")] = total.into();
    report["truncated"] = (total > limit.0).into();
    Ok(report)
}

/// For these reasons the detail is a value of a ledger line.
fn names_a_value(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::UnknownValue | Reason::NoTarget | Reason::MissingDriver
    )
}

/// Rows that differ only by a value of a ledger line are added up.
fn without_values(rows: Vec<UnallocatedRow>) -> Vec<UnallocatedRow> {
    let mut out: Vec<UnallocatedRow> = Vec::new();
    for mut row in rows {
        if names_a_value(row.reason) {
            row.detail.clear();
        }
        let same = out.iter_mut().find(|o| {
            (&o.object, o.reason, &o.rule, &o.detail)
                == (&row.object, row.reason, &row.rule, &row.detail)
        });
        match same {
            Some(o) => o.amount += row.amount,
            None => out.push(row),
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.amount.abs()));
    out
}

fn tools() -> Vec<Value> {
    let path = json!({
        "type": "string",
        "description": "The .costcraft document, relative to the read root",
    });
    let limit = json!({
        "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": Limit::default().0,
        "description": "Most rows to return. The answer states the total and whether it was cut",
    });
    let period = |what: &str| json!({ "type": "string", "pattern": "^[0-9]{4}-(0[1-9]|1[0-2])$", "description": what });
    let text = |what: &str| json!({ "type": "string", "description": what });
    let texts =
        |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
    let commands = json!({
        "type": "array", "minItems": 1,
        "description": COMMANDS,
        "items": {
            "type": "object",
            "properties": { "command": { "type": "string" } },
            "required": ["command"],
        },
        "examples": [command_examples()],
    });
    let run = |more: Value, required: &[&str]| {
        let mut properties = json!({
            "path": path,
            "version": { "type": "string", "default": "actuals", "description": "Version to run" },
            "period": period("Period to run, such as 2026-03"),
            "to": period("Last period of a range that starts at `period`; figures are added up"),
            "scenario": text("Scenario laid over the version"),
            "limit": limit,
        });
        for (name, schema) in more.as_object().into_iter().flatten() {
            properties[name] = schema.clone();
        }
        let required: Vec<&str> = ["path", "period"].iter().chain(required).copied().collect();
        json!({
            "type": "object", "properties": properties, "required": required,
            "additionalProperties": false,
        })
    };
    let tool = |name: &str, title: &str, description: &str, schema: Value| {
        let reads = name != "propose_changes";
        json!({
            "name": name, "title": title, "description": description, "inputSchema": schema,
            "annotations": {
                "title": title, "readOnlyHint": reads, "destructiveHint": false,
                "idempotentHint": reads, "openWorldHint": false,
            },
        })
    };
    let reasons: Vec<Value> = Reason::ALL.iter().map(|r| json!(r)).collect();
    vec![
        tool(
            "describe_model",
            "Describe the model",
            "Settings, tiers, dimensions, metrics, rules, cost objects, versions with their \
             periods, scenarios and saved reports of a document. Start here. Rules and reports \
             are in the form that commands take.",
            json!({
                "type": "object",
                "properties": {
                    "path": path, "limit": limit,
                    "tier": text("List only the cost objects of this tier"),
                },
                "required": ["path"], "additionalProperties": false,
            }),
        ),
        tool(
            "run_model",
            "Run the model",
            "Calculates a version and period: what arrived at every tier, unallocated cost by \
             reason, warnings, and whether everything reconciles to the ledger total.",
            run(json!({}), &[]),
        ),
        tool(
            "tier_table",
            "Cost of a tier",
            "The cost objects of one tier with what arrived, what peers charged and the net cost. \
             A parent is the sum of the rows below it, so do not add both. With `per`, also the \
             unit cost; null means unknown.",
            run(
                json!({
                    "tier": text("Tier id"),
                    "per": text("Metric id for the unit cost, such as users"),
                }),
                &["tier"],
            ),
        ),
        tool(
            "unallocated",
            "Unallocated cost",
            "Cost that stopped before the last tier: where, why and by which rule, largest \
             first. Details that quote ledger lines are withheld unless the user allowed them.",
            run(json!({}), &[]),
        ),
        tool(
            "rule_table",
            "Allocation rules at work",
            "What each allocation rule moved, what it claimed but could not divide, and its \
             warnings.",
            run(json!({}), &[]),
        ),
        tool(
            "trace_figure",
            "Trace a figure",
            "Explains the cost of an object, net of what it passed to its peers: the rules that brought it with their \
             driver weights, nearest first, and the ledger lines behind it, largest share first. \
             The lines are withheld unless the user allowed them.",
            run(
                json!({
                    "object": text("Cost object to explain"),
                    "from": text("Explain only what this cost object passed on to it"),
                    "arrived": {
                        "type": "boolean",
                        "description": "Explain what arrived from the ledger or the tier before, \
                                        without its peers",
                    },
                }),
                &["object"],
            ),
        ),
        tool(
            "compare_runs",
            "Compare two runs",
            "Two results side by side by cost object, such as actuals and budget. Side b is \
             side a with at least one of the `with_` arguments changed. Each tier ends with the \
             cost that stopped before it.",
            run(
                json!({
                    "with_version": text("Version of side b"),
                    "with_scenario": text("Scenario of side b"),
                    "with_period": period("Period of side b"),
                    "with_to": period("Last period of side b, for a range from `with_period`"),
                }),
                &[],
            ),
        ),
        tool(
            "breakdown",
            "Break cost down",
            "The cost of a tier by whatever `rows` and `columns` name, exact to the ledger, with \
             filters and a comparison. Each is one of: object, group, period, quarter, year, \
             reason, dimension:ID (of the ledger lines), through:TIER (an earlier tier the cost \
             came through), category:TAXONOMY, top-category:TAXONOMY, attribute:ID (of the cost \
             objects). Figures are rounded so that every column adds up; shares are fractions \
             of 1. dimension: is withheld unless the user allowed ledger lines. The `report` in \
             the answer is what put_report takes to keep the question.",
            run(
                json!({
                    "tier": text("Tier id"),
                    "rows": {
                        "type": "array", "items": { "type": "string" },
                        "minItems": 1, "maxItems": MAX_ROW_AXES, "default": ["object"],
                        "description": "Levels of rows, outermost first",
                    },
                    "columns": text("What the columns are, such as period"),
                    "where": texts("Keep only these, such as \"through:towers=TW-DESK\". Objects \
                                    and categories go by id"),
                    "except": texts("Leave these out, written like `where`"),
                    "include": {
                        "enum": ["everything", "allocated", "unallocated"],
                        "default": "everything",
                    },
                    "top": {
                        "type": "integer", "minimum": 1,
                        "description": "Most members to tell apart at each level; the rest are \
                                        added together",
                    },
                    "sort": { "enum": ["value", "change", "name"], "default": "value" },
                    "against": text("Compare with version:ID, previous_periods or previous_year"),
                    "show": {
                        "enum": ["amounts", "share_of_row", "share_of_column"],
                        "default": "amounts",
                    },
                }),
                &["tier"],
            ),
        ),
        tool(
            "read_report",
            "Read a saved report",
            "The figures of a report the user saved, for the periods asked. describe_model lists \
             the reports. Withheld when it reads values of ledger lines and the user did not \
             allow them.",
            run(json!({ "report": text("Report id") }), &["report"]),
        ),
        tool(
            "ledger_values",
            "Values behind stopped cost",
            "The distinct values of a dimension among the ledger lines that stopped for a \
             reason, with line counts and amounts, largest first. Use it to find what a new rule \
             should match. Withheld unless the user allowed ledger lines.",
            run(
                json!({
                    "dimension": text("Dimension id, such as vendor"),
                    "reason": { "enum": reasons, "default": "no_match" },
                }),
                &["dimension"],
            ),
        ),
        tool(
            "preview_changes",
            "Preview changes",
            "Applies commands to a copy and shows which figures would change (a before, b \
             after). Nothing is written.",
            run(json!({ "commands": commands }), &["commands"]),
        ),
        tool(
            "propose_changes",
            "Write a proposal",
            "Writes commands with their reason to a proposal file for the user to review. The \
             document does not change until the user approves. Refused if the commands do not \
             apply cleanly. Preview them first.",
            json!({
                "type": "object",
                "properties": {
                    "path": path,
                    "title": text("A few words; the file is named after it"),
                    "reason": text("Why the change is right, for the user who approves it"),
                    "commands": commands,
                    "evidence": texts("Figures and facts the reason rests on"),
                    "unsure": texts("What you looked at and could not settle"),
                },
                "required": ["path", "title", "reason", "commands"],
                "additionalProperties": false,
            }),
        ),
    ]
}

const COMMANDS: &str = "Commands, applied in order as one change. `put_` adds an item or \
    replaces the one with the same id, whole; `position` places a rule among the others, counting \
    from 0. The first assignment rule that matches a line decides. put_tier, put_dimension, \
    put_metric, put_object, put_assignment_rule, put_allocation_rule, put_scenario and put_report \
    take the item under `tier`, `dimension`, `metric`, `object`, `rule`, `scenario` or `report`; \
    `position` also orders reports; the matching \
    remove_ commands take `id`. Tests: in, not_in, contains, starts_with, \"empty\", \
    \"not_empty\". Placement `to`: {\"object\": id}, {\"follow\": dimension} or \"exclude\". \
    Selections: \"all\", {\"list\": [ids]}, {\"where\": [clauses]}, {\"under\": parent id}. \
    Methods: driver, shares, amounts, follow, hold. Decimals are strings.";

fn command_examples() -> Value {
    json!([
        { "command": "put_object", "object":
            { "id": "IT-CLOUD", "name": "Cloud services", "tier": "cost-items" } },
        { "command": "put_assignment_rule", "position": 0, "rule":
            { "id": "cloud", "name": "Cloud vendors",
              "when": [{ "dimension": "vendor", "test": { "in": ["Example Cloud"] } }],
              "to": { "object": "IT-CLOUD" } } },
        { "command": "put_allocation_rule", "rule":
            { "id": "by-users", "name": "Applications by users", "tier": "applications",
              "sources": "all", "reach": "next_tier",
              "method": { "driver": { "metric": "users", "targets": "all" } } } },
        { "command": "put_allocation_rule", "rule":
            { "id": "cloud-shares", "name": "Cloud by fixed shares", "tier": "cost-items",
              "sources": { "list": ["IT-CLOUD"] },
              "method": { "shares": [{ "object": "HOSTING", "value": "60" }] } } },
        { "command": "set_metric_values", "metric": "users", "version": "actuals",
          "period": "2026-03", "values": [{ "object": "APP-CRM", "value": "300" }] },
        { "command": "put_report", "report":
            { "id": "units-by-month", "name": "Business units by month", "analysis":
                { "tier": "business-units", "rows": ["object"], "columns": "period" } } },
        { "command": "remove_allocation_rule", "id": "old-rule" },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_given_to_agents_are_real_commands() {
        let commands: Vec<Command> = serde_json::from_value(command_examples()).unwrap();
        let back = serde_json::to_value(&commands).unwrap();
        // A misspelt field would be lost on the way.
        for (given, kept) in command_examples()
            .as_array()
            .unwrap()
            .iter()
            .zip(back.as_array().unwrap())
        {
            for key in given.as_object().unwrap().keys() {
                assert!(kept.get(key).is_some(), "{key} in {given}");
            }
        }
    }

    #[test]
    fn names_that_windows_reads_as_something_else_are_refused() {
        for bad in [
            "con",
            "NUL.costcraft",
            "com1.x",
            "LPT¹",
            "a:b",
            "a.",
            "a ",
            "con .txt",
        ] {
            assert!(!is_plain_name(bad), "{bad}");
        }
        for good in ["model.costcraft", "console", "com10", "Perché no.costcraft"] {
            assert!(is_plain_name(good), "{good}");
        }
    }

    #[test]
    fn a_message_that_is_too_long_is_skipped_whole() {
        let mut input = vec![b'x'; MAX_MESSAGE + 10];
        input.extend(b"\nnext\n");
        let mut input = std::io::BufReader::new(&input[..]);
        assert_eq!(read_message(&mut input).unwrap(), Some(Err(())));
        assert_eq!(
            read_message(&mut input).unwrap(),
            Some(Ok(b"next\n".to_vec()))
        );
        assert_eq!(read_message(&mut input).unwrap(), None);
    }
}
