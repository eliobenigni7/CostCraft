//! The MCP server, spoken to as an agent would.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::*;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

struct Agent {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    last_id: u64,
}

impl Agent {
    fn start(dir: &Path, more: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .current_dir(dir)
            .args([
                "mcp",
                "--automation-read-root",
                "in",
                "--automation-write-root",
                "out",
            ])
            .args(more)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            last_id: 0,
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.last_id += 1;
        let id = self.last_id;
        self.send(
            &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string(),
        );
        let answer = self.receive();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// The text of a tool result, and whether it is an error.
    fn tool(&mut self, name: &str, arguments: Value) -> (String, bool) {
        let answer = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        let result = &answer["result"];
        (
            result["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{answer}"))
                .into(),
            result["isError"].as_bool().unwrap(),
        )
    }

    fn figures(&mut self, name: &str, arguments: Value) -> Value {
        let (text, failed) = self.tool(name, arguments);
        assert!(!failed, "{name}: {text}");
        serde_json::from_str(&text).unwrap()
    }

    fn refusal(&mut self, name: &str, arguments: Value) -> String {
        let (text, failed) = self.tool(name, arguments);
        assert!(failed, "{name}: {text}");
        text
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}

/// `in/m.costcraft` with the small model, an empty `out`, and a copy outside both.
fn folders() -> TempDir {
    let dir = tempdir().unwrap();
    std::fs::create_dir(dir.path().join("in")).unwrap();
    std::fs::create_dir(dir.path().join("out")).unwrap();
    small_model(&dir.path().join("in"));
    std::fs::copy(
        dir.path().join("in/m.costcraft"),
        dir.path().join("outside.costcraft"),
    )
    .unwrap();
    dir
}

fn march(more: Value) -> Value {
    let mut arguments = json!({ "path": "m.costcraft", "period": "2026-03" });
    for (key, value) in more.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    arguments
}

#[test]
fn it_does_not_start_without_both_roots() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    std::fs::create_dir(dir.join("in")).unwrap();
    std::fs::write(dir.join("file"), "").unwrap();
    refused(dir, 2, &["mcp"]);
    refused(dir, 2, &["mcp", "--automation-read-root", "in"]);
    refused(dir, 2, &["mcp", "--automation-write-root", "in"]);
    for bad in ["missing", "file"] {
        refused(
            dir,
            2,
            &[
                "mcp",
                "--automation-read-root",
                "in",
                "--automation-write-root",
                bad,
            ],
        );
        refused(
            dir,
            2,
            &[
                "mcp",
                "--automation-read-root",
                bad,
                "--automation-write-root",
                "in",
            ],
        );
    }
}

#[test]
fn it_speaks_the_protocol_and_survives_nonsense() {
    let dir = folders();
    let mut agent = Agent::start(dir.path(), &[]);
    let hello = |version: &str| {
        json!({ "protocolVersion": version, "capabilities": {},
                "clientInfo": { "name": "Test agent", "version": "1" } })
    };
    let answer = agent.request("initialize", hello("2025-06-18"));
    assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(answer["result"]["serverInfo"]["name"], "costcraft");
    let answer = agent.request("initialize", hello("1999-01-01"));
    assert_eq!(answer["result"]["protocolVersion"], "2025-11-25");
    // Neither of these is answered: the next answer belongs to the ping.
    agent.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    agent.send("");
    assert_eq!(agent.request("ping", json!({}))["result"], json!({}));

    let deep = "[".repeat(100_000);
    for (line, code) in [
        ("{not json", -32700),
        (deep.as_str(), -32700),
        ("[]", -32600),
        ("42", -32600),
        (r#"{"id":1,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":1}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#, -32600),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"server/discover"}"#,
            -32601,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[]}"#,
            -32602,
        ),
        (r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#, -32602),
        (r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#, -32602),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rm"}}"#,
            -32602,
        ),
    ] {
        agent.send(line);
        let answer = agent.receive();
        assert_eq!(answer["error"]["code"], code, "{line:.80} gave {answer}");
    }
    let mut raw = vec![0xff, 0xfe, b'\n'];
    raw.extend(vec![b' '; 17 * 1024 * 1024]);
    raw.push(b'\n');
    agent.input.as_mut().unwrap().write_all(&raw).unwrap();
    assert_eq!(agent.receive()["error"]["code"], -32700);
    assert_eq!(agent.receive()["error"]["code"], -32600);

    let answer = agent.request("tools/list", json!({}));
    let tools = answer["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 12);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(
            tool["annotations"]["readOnlyHint"],
            tool["name"] != "propose_changes"
        );
    }
}

#[test]
fn paths_stay_inside_the_read_root() {
    let dir = folders();
    let root = dir.path();
    std::fs::create_dir(root.join("in/sub")).unwrap();
    std::fs::copy(
        root.join("outside.costcraft"),
        root.join("in/sub/n.costcraft"),
    )
    .unwrap();
    let mut agent = Agent::start(root, &[]);
    let absolute = |name: &str| root.join(name).to_str().unwrap().to_string();
    for good in [
        "m.costcraft".into(),
        "./sub/n.costcraft".into(),
        absolute("in/m.costcraft"),
    ] {
        agent.figures("describe_model", json!({ "path": good }));
    }
    let mut bad: Vec<String> = [
        "",
        ".",
        "../outside.costcraft",
        "sub/../../outside.costcraft",
        "sub/../m.costcraft",
        "missing.costcraft",
        "ledger.csv",
        "/etc/passwd",
        "C:m.costcraft",
        r"C:\Windows\win.ini",
        r"\\localhost\c$\outside.costcraft",
        "//localhost/c$/outside.costcraft",
        r"\\?\C:\outside.costcraft",
        r"\\.\pipe\x",
        "NUL",
        "con.costcraft",
        "m.costcraft:stream",
        "m.costcraft.",
        "m.costcraft\0",
    ]
    .map(String::from)
    .to_vec();
    bad.push(absolute("outside.costcraft"));
    bad.push(absolute("in/../outside.costcraft"));
    // A link inside the root that leads out of it. A junction needs no privilege on Windows.
    #[cfg(windows)]
    {
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J", "link", ".."])
            .current_dir(root.join("in"))
            .output()
            .unwrap();
        assert!(made.status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("..", root.join("in/link")).unwrap();
    assert!(root.join("in/link/outside.costcraft").exists());
    bad.push("link/outside.costcraft".into());
    for path in bad {
        let said = agent.refusal("describe_model", json!({ "path": path }));
        assert!(said.contains("read root"), "{path:?}: {said}");
    }
}

#[test]
fn an_agent_reads_figures_and_ledger_lines_stay_withheld() {
    let dir = folders();
    let mut agent = Agent::start(dir.path(), &[]);
    let model = agent.figures(
        "describe_model",
        json!({ "path": "m.costcraft", "limit": 1 }),
    );
    assert_eq!(
        (&model["cost_objects_total"], &model["truncated"]),
        (&json!(4), &json!(true))
    );
    assert_eq!(model["cost_objects"].as_array().unwrap().len(), 1);
    assert_eq!(model["assignment_rules"][0]["id"], "staff");
    let run = agent.figures("run_model", march(json!({})));
    assert_eq!(
        (&run["reconciles"], &run["ledger_total"]),
        (&json!(true), &json!("1350.1"))
    );
    let table = march(json!({ "tier": "applications", "per": "users" }));
    assert_eq!(
        agent.figures("tier_table", table)["objects"][0]["net"],
        "1050"
    );
    let rules = agent.figures("rule_table", march(json!({})));
    assert_eq!(rules["rules_total"], 2);
    let compared = agent.figures("compare_runs", march(json!({ "with_period": "2026-02" })));
    assert_eq!(compared["b"]["ledger_total"], "0");

    let trace = agent.figures("trace_figure", march(json!({ "object": "CRM" })));
    assert_eq!(trace["amount"], "1050");
    assert_eq!(trace["steps"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&trace["lines"], &trace["lines_total"]),
        (&json!([]), &json!(2))
    );
    assert!(
        trace["withheld"]
            .as_str()
            .unwrap()
            .contains("--share-ledger-lines")
    );
    let stopped = agent.figures("unallocated", march(json!({})));
    assert_eq!(stopped["total"], "50.1");
    let values = march(json!({ "dimension": "vendor" }));
    assert!(
        agent
            .refusal("ledger_values", values.clone())
            .contains("--share-ledger-lines")
    );
    for text in [trace, stopped] {
        let text = text.to_string();
        for secret in ["Secret-Project", "Unknown Vendor", "Payroll", "ledger.csv"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }

    assert!(!model.to_string().contains("ledger.csv"));

    // A rule that finds no target in the last tier warns, and the warning names a ledger value.
    let by_vendor = json!([{ "command": "put_allocation_rule", "rule": {
        "id": "peers", "name": "Peers", "tier": "applications", "reach": "peers",
        "sources": { "list": ["CRM"] },
        "method": { "driver": { "metric": "users", "targets": "all", "matching": "vendor" } } } }]);
    write_json(dir.path(), "peers.json", &by_vendor);
    ok(dir.path(), &["apply", "in/m.costcraft", "peers.json"]);
    let run = agent.figures("run_model", march(json!({})));
    let trace = agent.figures("trace_figure", march(json!({ "object": "CRM" })));
    assert!(!run["warnings"].as_array().unwrap().is_empty());
    for text in [run.to_string(), trace.to_string()] {
        assert!(
            !text.contains("Payroll") && !text.contains("Example Cloud"),
            "{text}"
        );
    }

    // Arguments that do not fit come back to the agent as something to correct.
    agent.refusal("run_model", json!({ "path": "m.costcraft" }));
    agent.refusal("run_model", march(json!({ "perod": "2026-03" })));
    agent.refusal("run_model", march(json!({ "limit": 0 })));
    agent.refusal("compare_runs", march(json!({})));
    agent.refusal("trace_figure", march(json!({ "object": "NOPE" })));

    let mut agent = Agent::start(dir.path(), &["--share-ledger-lines"]);
    let run = agent.figures("run_model", march(json!({})));
    assert!(run["warnings"].to_string().contains("Payroll"));
    let found = agent.figures("ledger_values", values);
    assert_eq!(
        found["values"],
        json!([{ "value": "Unknown Vendor GmbH", "lines": 1, "amount": "50" }])
    );
    let unknown = march(json!({ "dimension": "application", "reason": "unknown_value" }));
    let found = agent.figures("ledger_values", unknown);
    assert_eq!(found["values"][0]["value"], "Secret-Project");
    let trace = agent.figures(
        "trace_figure",
        march(json!({ "object": "CRM", "limit": 1 })),
    );
    assert_eq!(trace["lines"][0]["row"], 2);
    assert_eq!(trace["truncated"], true);
    let stopped = agent.figures("unallocated", march(json!({})));
    assert!(stopped.to_string().contains("Secret-Project"));
}

#[test]
fn a_proposal_changes_nothing_until_the_user_approves_it() {
    let dir = folders();
    let root = dir.path();
    let before = std::fs::read(root.join("in/m.costcraft")).unwrap();
    let mut agent = Agent::start(root, &[]);
    agent.request(
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": { "name": "Test agent", "version": "1" } }),
    );
    let commands = json!([
        { "command": "put_assignment_rule", "rule": { "id": "rest", "name": "The rest",
            "to": { "object": "CLOUD" } } },
        { "command": "put_object", "object":
            { "id": "NEW", "name": "New", "tier": "applications", "aliases": ["Secret-Project"] } },
    ]);
    let effect = agent.figures("preview_changes", march(json!({ "commands": commands })));
    assert_eq!(effect["unallocated_before"]["no_match"], "50");
    assert_eq!(effect["unallocated_after"]["no_match"], Value::Null);
    let cloud = effect["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["object"] == "CLOUD")
        .unwrap();
    assert_eq!(cloud["delta"], "50");

    let propose = |title: &str, commands: &Value| {
        json!({ "path": "m.costcraft", "title": title, "reason": "It matches nothing today",
                "commands": commands, "unsure": ["Whether it is cloud at all"] })
    };
    let title = "../../Place the rest: CON\\x";
    let written = agent.figures("propose_changes", propose(title, &commands));
    assert_eq!(written["written"], "proposal-place-the-rest-con-x.json");
    let again = agent.figures("propose_changes", propose(title, &commands));
    assert_eq!(again["written"], "proposal-place-the-rest-con-x-2.json");
    let broken = json!([{ "command": "remove_object", "id": "NOPE" }]);
    agent.refusal("propose_changes", propose("Broken", &broken));
    agent.refusal("propose_changes", propose("Empty", &json!([])));
    assert_eq!(root.join("out").read_dir().unwrap().count(), 2);
    assert_eq!(std::fs::read(root.join("in/m.costcraft")).unwrap(), before);
    drop(agent);

    let (file, proposal) = ("in/m.costcraft", "out/proposal-place-the-rest-con-x.json");
    let shown = ok(
        root,
        &["proposal", "show", file, proposal, "--period", "2026-03"],
    );
    for text in [
        "Test agent over MCP",
        "It matches nothing today",
        "The rest",
        "CLOUD",
        "350.10",
    ] {
        assert!(shown.contains(text), "{text} in {shown}");
    }
    let approve = ["proposal", "approve", file, proposal, "--author", "Ada"];
    ok(root, &approve);
    let run = ok_json(root, &["run", file, "--period", "2026-03"]);
    assert_eq!(run["unallocated"]["no_match"], Value::Null);
    let journal = costcraft_io::open(&root.join(file)).unwrap().document;
    let last = journal.journal().last().unwrap();
    assert_eq!(last.author, "Test agent over MCP, approved by Ada");
    assert_eq!(last.changes.len(), 2);

    // The second one was prepared on what is now an older revision.
    let second = "out/proposal-place-the-rest-con-x-2.json";
    let shown = ok_json(
        root,
        &["proposal", "show", file, second, "--period", "2026-03"],
    );
    assert!(shown["doubt"].as_str().unwrap().contains("revision"));
    assert!(refused(root, 1, &["proposal", "approve", file, second]).contains("revision"));
    ok(root, &["proposal", "approve", file, second, "--stale"]);

    // A proposal for one document does not slip into another.
    let mut other: Value =
        serde_json::from_slice(&std::fs::read(root.join(second)).unwrap()).unwrap();
    other["model"] = "Another company".into();
    write_json(root, "other.json", &other);
    let refusal = refused(root, 1, &["proposal", "approve", file, "other.json"]);
    assert!(refusal.contains("Another company"));
}

#[test]
fn breakdowns_answer_an_agent_but_never_by_ledger_values_unasked() {
    let dir = folders();
    let dir = dir.path();
    let secret = json!([
        { "command": "put_report", "report": { "id": "payroll", "name": "One vendor",
          "analysis": { "tier": "applications", "rows": ["object"], "filters":
            [{ "axis": "dimension:vendor", "keys": [{ "value": "payroll" }] }] } } },
        { "command": "put_report", "report": { "id": "apps", "name": "Applications",
          "analysis": { "tier": "applications", "rows": ["object"] } } },
    ]);
    write_json(&dir.join("in"), "reports.json", &secret);
    ok(&dir.join("in"), &["apply", "m.costcraft", "reports.json"]);

    let mut agent = Agent::start(dir, &[]);
    let on = |more: Value| march(more);
    let by_source = agent.figures(
        "breakdown",
        on(json!({ "tier": "applications", "rows": ["object", "through:cost-items"] })),
    );
    assert_eq!(by_source["totals"][0], "1350.1");
    assert_eq!(by_source["truncated"], false);
    for hidden in [
        json!({ "tier": "applications", "rows": ["dimension:vendor"] }),
        json!({ "tier": "applications", "columns": "dimension:vendor" }),
        json!({ "tier": "applications", "where": ["dimension:vendor=Payroll"] }),
        json!({ "tier": "applications", "except": ["dimension:vendor=Payroll"] }),
    ] {
        let text = agent.refusal("breakdown", on(hidden));
        assert!(text.contains("--share-ledger-lines"), "{text}");
    }
    agent.refusal("read_report", on(json!({ "report": "payroll" })));
    let read = agent.figures("read_report", on(json!({ "report": "apps" })));
    assert_eq!(read["rows"][0]["name"], "CRM");
    let model = agent.figures("describe_model", json!({ "path": "m.costcraft" }));
    assert_eq!(model["reports"][0]["id"], "payroll");
    assert_eq!(
        model["reports"][0]["analysis"]["filters"][0]["keys"],
        json!([])
    );
    assert!(model["withheld"].is_string());
    let kept = json!({ "command": "put_report", "report": by_source["report"] });
    let changed = agent.figures("preview_changes", march(json!({ "commands": [kept] })));
    assert_eq!(changed["rows_total"], 0);

    let mut agent = Agent::start(dir, &["--share-ledger-lines"]);
    let vendors = agent.figures(
        "breakdown",
        on(json!({ "tier": "applications", "rows": ["dimension:vendor"], "top": 1 })),
    );
    assert_eq!(vendors["rows"][0]["name"], "Payroll");
    let read = agent.figures("read_report", on(json!({ "report": "payroll" })));
    assert_eq!(read["totals"][0], "1000");
}
