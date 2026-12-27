//! The built binary, end to end.

mod common;

use common::*;
use serde_json::{Value, json};
use tempfile::tempdir;

const MARCH: [&str; 2] = ["--period", "2026-03"];

fn row<'a>(report: &'a Value, list: &str, id: &str) -> &'a Value {
    report[list]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("{id} in {report}"))
}

#[test]
fn a_small_model_gives_the_figures_worked_out_by_hand() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);

    let run = ok_json(dir, &["run", "m.costcraft", MARCH[0], MARCH[1]]);
    assert_eq!(run["reconciles"], true);
    assert_eq!(run["ledger_total"], "1350.1");
    assert_eq!(
        run["unallocated"],
        json!({ "no_match": "50", "unknown_value": "0.1" })
    );

    let table = ["table", "m.costcraft", "applications", MARCH[0], MARCH[1]];
    let table_by_user = [&table[..], &["--per", "users"]].concat();
    let report = ok_json(dir, &table_by_user);
    let crm = row(&report, "objects", "CRM");
    assert_eq!(crm["net"], "1050");
    assert_eq!(crm["unit"], json!({ "quantity": "30", "unit_cost": "35" }));
    assert_eq!(row(&report, "objects", "ERP")["net"], "250");
    assert_eq!(report["average"]["unit_cost"], "32.5");
    assert_eq!(report["unallocated_before"], "50.1");
    let text = ok(dir, &table_by_user);
    assert!(
        text.contains("1350.10") && text.contains("35.0000"),
        "{text}"
    );

    // Without a value the unit cost is unknown, not zero, and the average leaves it out.
    write_json(
        dir,
        "gap.json",
        &json!([{ "command": "set_metric_values", "metric": "headcount", "version": "actuals",
                  "period": "2026-03", "values": [{ "object": "CRM", "value": "7" }] }]),
    );
    ok(dir, &["apply", "m.costcraft", "gap.json"]);
    let report = ok_json(dir, &[&table[..], &["--per", "headcount"]].concat());
    assert_eq!(
        row(&report, "objects", "ERP")["unit"],
        json!({ "quantity": null, "unit_cost": null })
    );
    assert_eq!(report["average"]["unit_cost"], "150");
    assert_eq!(report["average"]["objects_left_out"], 1);

    let trace = ok_json(dir, &["trace", "m.costcraft", "CRM", MARCH[0], MARCH[1]]);
    assert_eq!(trace["amount"], "1050");
    let step = trace["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["rule"] == "by-users")
        .unwrap();
    assert_eq!(
        (&step["weight"], &step["weight_total"], &step["amount"]),
        (&json!("30"), &json!("40"), &json!("750"))
    );
    let line = &trace["lines"][0];
    assert_eq!(
        (&line["file"], &line["row"], &line["share"]),
        (&json!("ledger.csv"), &json!(2), &json!("750"))
    );
    assert_eq!(line["dimensions"]["vendor"], "Payroll");

    let args = [
        "trace",
        "m.costcraft",
        "CRM",
        "--from",
        "CLOUD",
        "--limit",
        "1",
    ];
    let text = ok(dir, &[&args[..], &MARCH].concat());
    assert!(text.contains("CLOUD") && text.contains("300.00"), "{text}");

    let rules = ok_json(dir, &["rules", "m.costcraft", MARCH[0], MARCH[1]]);
    assert_eq!(row(&rules, "rules", "by-tag")["moved"], "300");
    assert_eq!(row(&rules, "rules", "by-tag")["unallocated"], "0.1");
    let stopped = ok(dir, &["unallocated", "m.costcraft", MARCH[0], MARCH[1]]);
    assert!(stopped.contains("Secret-Project"), "{stopped}");
    let moves = ok_json(dir, &["moves", "m.costcraft", MARCH[0], MARCH[1]]);
    assert!(
        moves["moves"]
            .as_array()
            .unwrap()
            .contains(&json!({ "from": "STAFF", "to": "ERP", "amount": "250" }))
    );
}

#[test]
fn the_sample_goes_all_the_way() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    ok(
        dir,
        &[
            "sample",
            "s.costcraft",
            "--lines",
            "200",
            "--sources",
            "src",
        ],
    );
    assert!(dir.join("src").read_dir().unwrap().count() >= 3);
    let info = ok_json(dir, &["info", "s.costcraft"]);
    assert!(info["scenarios"].as_array().is_some_and(|s| !s.is_empty()));
    assert!(ok(dir, &["info", "s.costcraft"]).contains("2026-03"));

    let run = ok_json(dir, &["run", "s.costcraft", MARCH[0], MARCH[1]]);
    assert_eq!(run["reconciles"], true);
    let quarter = ["--period", "2026-01", "--to", "2026-03"];
    let range = ok_json(dir, &[&["run", "s.costcraft"][..], &quarter].concat());
    assert_eq!(range["periods"].as_array().unwrap().len(), 3);
    assert_eq!(range["reconciles"], true);

    for tier in info["tiers"].as_array().unwrap() {
        let tier = tier["id"].as_str().unwrap();
        let args = ["table", "s.costcraft", tier, "--per", "users"];
        ok(dir, &[&args[..], &quarter].concat());
    }
    let last = info["tiers"].as_array().unwrap().last().unwrap()["id"]
        .as_str()
        .unwrap();
    let table = ok_json(dir, &["table", "s.costcraft", last, MARCH[0], MARCH[1]]);
    let object = table["objects"][0]["id"].as_str().unwrap();
    let trace = ok_json(dir, &["trace", "s.costcraft", object, MARCH[0], MARCH[1]]);
    assert!(!trace["lines"].as_array().unwrap().is_empty());
    ok(
        dir,
        &[&["trace", "s.costcraft", object][..], &quarter].concat(),
    );

    let other = info["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] != "actuals")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let scenario = info["scenarios"][0]["id"].as_str().unwrap();
    for with in [
        ["--with-version", other],
        ["--with-scenario", scenario],
        ["--with-period", "2026-02"],
    ] {
        let args = [&["compare", "s.costcraft", MARCH[0], MARCH[1]][..], &with].concat();
        ok(dir, &args);
        assert!(!ok_json(dir, &args)["rows"].as_array().unwrap().is_empty());
    }

    // The next month of the sample is read through the profiles its file already holds.
    let sources = info["sources"].to_string();
    for (kind, file, source) in [
        ("ledger", "src/ledger-2026-04.csv", "general-ledger"),
        ("metrics", "src/metrics-2026-04.csv", "driver-data"),
    ] {
        assert!(sources.contains(source), "{sources}");
        ok(
            dir,
            &["import", kind, "s.costcraft", file, "--source", source],
        );
    }
    let april = ok_json(dir, &["run", "s.costcraft", "--period", "2026-04"]);
    assert_eq!(april["reconciles"], true);
    assert_ne!(april["ledger_total"], "0");

    let export = [&["export", "s.costcraft"][..], &quarter].concat();
    ok(dir, &[&export[..], &["--xlsx", "out.xlsx"]].concat());
    assert!(dir.join("out.xlsx").metadata().unwrap().len() > 1000);
    refused(dir, 1, &[&export[..], &["--xlsx", "out.xlsx"]].concat());
    ok(dir, &[&export[..], &["--csv", "out"]].concat());
    assert!(dir.join("out").read_dir().unwrap().count() > 1);
    refused(dir, 1, &[&export[..], &["--csv", "out"]].concat());

    let at = ["--version", "actuals", "--period", "2026-02"];
    ok(dir, &[&["close", "s.costcraft"][..], &at].concat());
    let closed = ok_json(dir, &["info", "s.costcraft"]);
    assert_eq!(closed["versions"][0]["periods"][1]["closed"], true);
    refused(dir, 1, &[&["close", "s.costcraft"][..], &at].concat());
    ok(dir, &["check", "s.costcraft"]);
    assert_eq!(ok_json(dir, &["check", "s.costcraft"])["ok"], true);
    ok(dir, &[&["reopen", "s.costcraft"][..], &at].concat());

    let left = ok(
        dir,
        &["template", "export", "s.costcraft", "t.costcraft-template"],
    );
    assert!(left.contains("Left out"), "{left}");
    ok(
        dir,
        &[
            "new",
            "t.costcraft",
            "--template",
            "t.costcraft-template",
            "--name",
            "Next",
        ],
    );
    let info = ok_json(dir, &["info", "t.costcraft"]);
    assert_eq!(info["settings"]["name"], "Next");
    assert_eq!(info["counts"]["ledger_lines"], 0);
}

#[test]
fn an_unknown_source_is_proposed_and_nothing_is_imported() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    let revision = ok_json(dir, &["info", "m.costcraft"])["revision"].clone();
    std::fs::write(
        dir.join("bill.csv"),
        "date,vendor,amount,currency\n2026-04-01,Example Cloud,12.5,EUR\n2026-04-02,Payroll,7.25,EUR\n",
    )
    .unwrap();
    let import = [
        "import",
        "ledger",
        "m.costcraft",
        "bill.csv",
        "--source",
        "bill",
    ];
    let out = call(dir, &import);
    assert_eq!(out.status.code(), Some(1));
    let mut draft: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(draft["profile"]["id"], "bill");
    assert_eq!(ok_json(dir, &["info", "m.costcraft"])["revision"], revision);
    let inspected = ok_json(
        dir,
        &["inspect", "m.costcraft", "bill.csv", "--kind", "ledger"],
    );
    assert_eq!(inspected["profile"]["content"], draft["profile"]["content"]);

    // An open question blocks; a settled draft imports and is remembered.
    draft["questions"] = json!(["Is 04/03 in March or April?"]);
    write_json(dir, "draft.json", &draft);
    let with_draft = [&import[..], &["--profile", "draft.json"]].concat();
    assert!(refused(dir, 1, &with_draft).contains("open questions"));
    draft["questions"] = json!([]);
    write_json(dir, "draft.json", &draft);
    let dry = ok_json(dir, &[&with_draft[..], &["--dry-run"]].concat());
    assert_eq!((&dry["saved"], &dry["rows"]), (&json!(false), &json!(2)));
    assert_eq!(ok_json(dir, &["info", "m.costcraft"])["revision"], revision);
    refused(
        dir,
        1,
        &[&with_draft[..], &["--control-total", "19.74"]].concat(),
    );
    let done = ok_json(
        dir,
        &[&with_draft[..], &["--control-total", "19.75"]].concat(),
    );
    assert_eq!(done["totals"]["EUR"], "19.75");
    // The same file twice is refused, until it replaces the first.
    refused(dir, 1, &import);
    ok(dir, &[&import[..], &["--replace"]].concat());
    let april = ok_json(dir, &["run", "m.costcraft", "--period", "2026-04"]);
    assert_eq!(april["ledger_total"], "19.75");
}

#[test]
fn metrics_objects_and_taxonomies_come_from_files() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    std::fs::write(
        dir.join("objects.csv"),
        "id,name,tier,parent,pass_through,aliases\nHR,People portal,applications,,,\n",
    )
    .unwrap();
    ok(dir, &["import", "objects", "m.costcraft", "objects.csv"]);
    std::fs::write(
        dir.join("users.csv"),
        "period,metric,object,value\n2026-03,users,HR,60\n",
    )
    .unwrap();
    write_json(
        dir,
        "users.json",
        &json!({
            "id": "directory",
            "format": { "delimiter": ",", "decimal_mark": "point", "dates": "year_first" },
            "content": { "metrics": { "metric": { "column": "metric" },
                "period": { "column": "period" }, "object": "object", "value": "value" } },
        }),
    );
    let import = [
        "m.costcraft",
        "users.csv",
        "--source",
        "directory",
        "--profile",
        "users.json",
    ];
    refused(dir, 1, &[&["import", "ledger"][..], &import].concat());
    ok(dir, &[&["import", "metrics"][..], &import].concat());
    let args = ["table", "m.costcraft", "applications", MARCH[0], MARCH[1]];
    let report = ok_json(dir, &args);
    assert_eq!(row(&report, "objects", "HR")["net"], "600");

    std::fs::write(dir.join("t.csv"), "id,name,parent\na,A,\na.b,B,a\n").unwrap();
    let args = ["--id", "own", "--name", "Own", "--taxonomy-version", "1"];
    ok(
        dir,
        &[&["import", "taxonomy", "m.costcraft", "t.csv"][..], &args].concat(),
    );
    assert_eq!(
        ok_json(dir, &["info", "m.costcraft"])["counts"]["taxonomies"],
        2
    );
}

#[test]
fn refusals_say_why_and_change_nothing() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    let before = std::fs::read(dir.join("m.costcraft")).unwrap();

    // Wrong usage.
    refused(dir, 2, &["run", "m.costcraft"]);
    refused(dir, 2, &["run", "m.costcraft", "--period", "March"]);
    refused(dir, 2, &["compare", "m.costcraft", MARCH[0], MARCH[1]]);
    refused(dir, 2, &["export", "m.costcraft", MARCH[0], MARCH[1]]);
    refused(dir, 2, &["undo", "m.costcraft"]);

    // Refused or failed.
    refused(dir, 1, &["new", "m.costcraft"]);
    refused(dir, 1, &["sample", "m.costcraft"]);
    refused(dir, 1, &["new", "x.costcraft", "--currency", "euro"]);
    refused(dir, 1, &["info", "missing.costcraft"]);
    refused(dir, 1, &["info", "ledger.csv"]);
    refused(
        dir,
        1,
        &[
            "run",
            "m.costcraft",
            MARCH[0],
            MARCH[1],
            "--version",
            "plan",
        ],
    );
    refused(
        dir,
        1,
        &["run", "m.costcraft", MARCH[0], MARCH[1], "--to", "2026-02"],
    );
    refused(
        dir,
        1,
        &["run", "m.costcraft", MARCH[0], MARCH[1], "--to", "9998-01"],
    );
    refused(
        dir,
        1,
        &["trace", "m.costcraft", "NOPE", MARCH[0], MARCH[1]],
    );
    assert!(
        refused(
            dir,
            1,
            &["table", "m.costcraft", "nope", MARCH[0], MARCH[1]]
        )
        .contains("cost-items")
    );
    refused(
        dir,
        1,
        &[
            "table",
            "m.costcraft",
            "applications",
            MARCH[0],
            MARCH[1],
            "--per",
            "hours",
        ],
    );
    write_json(
        dir,
        "bad.json",
        &json!([{ "command": "remove_object", "id": "CRM" },
                                        { "command": "remove_object", "id": "NOPE" }]),
    );
    refused(dir, 1, &["apply", "m.costcraft", "bad.json"]);
    write_json(
        dir,
        "good.json",
        &json!([{ "command": "remove_object", "id": "ERP" }]),
    );
    assert!(
        ok(dir, &["apply", "m.costcraft", "good.json", "--dry-run"]).contains("Nothing was saved")
    );

    assert_eq!(std::fs::read(dir.join("m.costcraft")).unwrap(), before);
    assert!(!dir.join("x.costcraft").exists());
}

#[test]
fn check_fails_when_a_period_cannot_be_calculated() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    ok(dir, &["check", "m.costcraft"]);
    // CRM charges ERP and ERP charges CRM.
    let charge = |id: &str, from: &str, to: &str| {
        json!({ "command": "put_allocation_rule", "rule": { "id": id, "name": id,
            "tier": "applications", "sources": { "list": [from] }, "reach": "peers",
            "method": { "shares": [{ "object": to, "value": "10" }] } } })
    };
    let one_way = json!([charge("there", "CRM", "ERP")]);
    let loops = json!([charge("back", "ERP", "CRM")]);
    write_json(dir, "one-way.json", &one_way);
    write_json(dir, "loop.json", &loops);
    ok(dir, &["apply", "m.costcraft", "one-way.json"]);

    // Net of its peers, CRM costs less than what arrived.
    let crm = ["trace", "m.costcraft", "CRM", MARCH[0], MARCH[1]];
    assert_eq!(ok_json(dir, &crm)["amount"], "945");
    let arrived = ok_json(dir, &[&crm[..], &["--arrived"]].concat());
    assert_eq!(arrived["amount"], "1050");

    let revision = ok_json(dir, &["info", "m.costcraft"])["revision"].clone();
    write_json(
        dir,
        "proposal.json",
        &json!({ "title": "Charge back", "author": "Agent", "reason": "Test",
            "revision": revision, "commands": loops }),
    );
    let show = call(
        dir,
        &[
            "proposal",
            "show",
            "m.costcraft",
            "proposal.json",
            MARCH[0],
            MARCH[1],
        ],
    );
    assert_eq!(show.status.code(), Some(1));
    let text = String::from_utf8(show.stdout).unwrap();
    assert!(text.contains("Charge back") && text.contains("effect on the figures is unknown"));

    ok(dir, &["apply", "m.costcraft", "loop.json"]);
    let out = call(dir, &["check", "m.costcraft"]);
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("CRM") && text.contains("ERP"), "{text}");
}

#[test]
fn cost_breaks_down_by_vendor_and_the_question_can_be_kept() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    let ask = [
        "breakdown",
        "m.costcraft",
        "applications",
        MARCH[0],
        MARCH[1],
        "--rows",
        "object,dimension:vendor",
    ];
    let report = ok_json(dir, &ask);
    let row = |name: &str, depth: u64| {
        let rows = report["rows"].as_array().unwrap();
        rows.iter()
            .find(|r| r["name"] == name && r["depth"] == depth)
            .unwrap_or_else(|| panic!("{name} in {report}"))["figures"][0]
            .clone()
    };
    // 1050 for CRM is 750 of staff by users and the 300 of cloud tagged with it.
    assert_eq!(row("CRM", 0), "1050");
    assert_eq!(row("Payroll", 1), "750");
    assert_eq!(report["totals"][0], "1350.1");

    let only = [
        &ask[..],
        &["--where", "object=ERP", "--save", "ERP vendors"],
    ]
    .concat();
    let text = ok(dir, &only);
    assert!(text.contains("250.00") && !text.contains("CRM"), "{text}");
    let saved = ok_json(dir, &["report", "list", "m.costcraft"]);
    assert_eq!(saved[0]["id"], "erp-vendors");
    let show = ["report", "show", "m.costcraft", "erp-vendors"];
    let show = [&show[..], &MARCH].concat();
    assert_eq!(ok_json(dir, &show)["totals"][0], "250");
    ok(dir, &[&show[..], &["--csv", "erp.csv"]].concat());
    refused(dir, 1, &[&show[..], &["--csv", "erp.csv"]].concat());

    let error = refused(dir, 1, &[&ask[..], &["--where", "object=NOBODY"]].concat());
    assert!(error.contains("NOBODY"), "{error}");
    refused(dir, 2, &[&ask[..], &["--sort", "sideways"]].concat());
    refused(dir, 1, &[&ask[..], &["--against", "version:gone"]].concat());
    refused(dir, 1, &[&ask[..], &["--against", "yesterday"]].concat());
}

#[test]
fn reports_are_added_and_delivered_without_the_broken_one() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    small_model(dir);
    ok(dir, &["report", "standard", "m.costcraft"]);
    refused(dir, 1, &["report", "standard", "m.costcraft"]);
    let deliver = ["report", "deliver", "m.costcraft", MARCH[0], MARCH[1]];
    ok(dir, &[&deliver[..], &["--html", "all.html"]].concat());
    ok(dir, &[&deliver[..], &["--xlsx", "all.xlsx"]].concat());
    refused(dir, 1, &[&deliver[..], &["--html", "all.html"]].concat());
    refused(dir, 2, &deliver);

    let broken = json!([{ "command": "put_report", "report":
        { "id": "gone", "name": "Gone", "analysis": { "tier": "nowhere", "rows": ["object"] } } }]);
    write_json(dir, "broken.json", &broken);
    ok(dir, &["apply", "m.costcraft", "broken.json"]);
    let error = refused(dir, 1, &[&deliver[..], &["--html", "rest.html"]].concat());
    assert!(
        error.contains("Gone") && error.contains("nowhere"),
        "{error}"
    );
    let page = std::fs::read_to_string(dir.join("rest.html")).unwrap();
    assert!(page.contains("by month") && !page.contains("Gone"));
}
