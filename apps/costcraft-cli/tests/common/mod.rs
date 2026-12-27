#![allow(dead_code)]
//! A small synthetic model built through the CLI, and helpers to call the binary.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

pub const BIN: &str = env!("CARGO_BIN_EXE_costcraft-cli");

pub fn call(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

/// Runs a command that must succeed and returns its text.
pub fn ok(dir: &Path, args: &[&str]) -> String {
    let out = call(dir, args);
    let text = String::from_utf8(out.stdout).unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{args:?}\n{error}\n{text}");
    text
}

/// Runs a command that must succeed and returns its JSON.
pub fn ok_json(dir: &Path, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_str(&ok(dir, &args)).unwrap()
}

/// Runs a command that must be refused with this exit code; returns its diagnostics.
pub fn refused(dir: &Path, code: i32, args: &[&str]) -> String {
    let out = call(dir, args);
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?}\n{error}");
    assert!(!error.is_empty(), "{args:?} says nothing on stderr");
    error
}

pub fn write_json(dir: &Path, name: &str, value: &Value) {
    std::fs::write(dir.join(name), value.to_string()).unwrap();
}

/// `m.costcraft` in March 2026: 1000.00 of staff, 300.10 of cloud and 50.00 that nothing
/// matches. Staff goes to two applications by users (30 and 10); cloud follows its tag.
pub fn small_model(dir: &Path) {
    ok(dir, &["new", "m.costcraft", "--name", "Test"]);
    let object = |id: &str, tier: &str| json!({ "command": "put_object", "object": { "id": id, "name": id, "tier": tier } });
    write_json(
        dir,
        "model.json",
        &json!([
            { "command": "remove_tier", "id": "towers" },
            { "command": "remove_tier", "id": "business-units" },
            object("STAFF", "cost-items"),
            object("CLOUD", "cost-items"),
            object("CRM", "applications"),
            object("ERP", "applications"),
            { "command": "put_assignment_rule", "rule": { "id": "staff", "name": "Staff",
                "when": [{ "dimension": "vendor", "test": { "in": ["Payroll"] } }],
                "to": { "object": "STAFF" } } },
            { "command": "put_assignment_rule", "rule": { "id": "cloud", "name": "Cloud",
                "when": [{ "dimension": "vendor", "test": { "in": ["Example Cloud"] } }],
                "to": { "object": "CLOUD" } } },
            { "command": "put_allocation_rule", "rule": { "id": "by-users", "name": "By users",
                "tier": "cost-items", "sources": { "list": ["STAFF"] },
                "method": { "driver": { "metric": "users", "targets": "all" } } } },
            { "command": "put_allocation_rule", "rule": { "id": "by-tag", "name": "By tag",
                "tier": "cost-items", "sources": { "list": ["CLOUD"] },
                "method": { "follow": { "dimension": "application" } } } },
            { "command": "set_metric_values", "metric": "users", "version": "actuals",
              "period": "2026-03", "values": [
                { "object": "CRM", "value": "30" }, { "object": "ERP", "value": "10" }] },
        ]),
    );
    ok(dir, &["apply", "m.costcraft", "model.json"]);
    std::fs::write(
        dir.join("ledger.csv"),
        "Month,Supplier,App,Amount\n\
         2026-03,Payroll,,1000.00\n\
         2026-03,Example Cloud,CRM,300.00\n\
         2026-03,Example Cloud,Secret-Project,0.10\n\
         2026-03,Unknown Vendor GmbH,,50.00\n",
    )
    .unwrap();
    write_json(
        dir,
        "profile.json",
        &json!({
            "id": "gl",
            "format": { "delimiter": ",", "decimal_mark": "point", "dates": "year_first" },
            "content": { "ledger": {
                "amount": { "signed": "Amount" }, "currency": { "fixed": "EUR" },
                "period": { "column": "Month" },
                "dimensions": { "vendor": "Supplier", "application": "App" } } },
        }),
    );
    ok(
        dir,
        &[
            "import",
            "ledger",
            "m.costcraft",
            "ledger.csv",
            "--source",
            "gl",
            "--profile",
            "profile.json",
            "--control-total",
            "1350.10",
        ],
    );
}
