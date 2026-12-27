# CostCraft

An offline, native Rust desktop workbench for technology cost management: import the ledger, allocate every cost through an explicit model, and trace any figure back to the line it came from.

**Status: early.** The whole path works, from import to trace, on synthetic data. It has not been used on a real ledger yet, there is no installer, and the file format may still change before 1.0.

## What it does

- **Import** a ledger or driver metrics from CSV or Excel. CostCraft proposes how to read a file and asks what the file does not settle, such as `1.234` or `03/04`. An import is applied whole or not at all.
- **Allocate** through the tiers you define: by driver, by fixed shares or amounts, by following a tag the line carries, or between peers. Every tier adds up to the ledger total.
- **Show what did not arrive.** A rule never guesses. Cost it cannot divide stays unallocated, with the place and the reason.
- **Trace** any figure back through each rule and driver to its ledger lines.
- **Compare** actuals with a budget, a month with another, or a version with a what-if scenario.
- **Break cost down** by anything the model or the ledger knows: each business unit by vendor, by month, by the application it pays for, against the budget or the months before. Click a figure to go one level deeper, down to its ledger lines.
- **Keep reports** in the file. They follow the periods you select, so next month needs no edit.
- **Close** a period, which then keeps the model it was closed with.
- **Deliver** reports as one page to mail or print, or as an Excel workbook with charts, and every table as Excel or CSV.
- **Let an agent help** over MCP. It can read, calculate and propose; only you can approve.

Everything stays on your computer. CostCraft makes no network requests.

## Try it

You need [Rust](https://rustup.rs); the right version installs itself.

```
cargo run --release -p costcraft
```

The start page can open a synthetic company to explore. The same from the command line:

```
cargo install --path apps/costcraft-cli
costcraft-cli sample demo.costcraft --sources demo-sources
costcraft-cli run demo.costcraft --period 2026-03
costcraft-cli unallocated demo.costcraft --period 2026-03
costcraft-cli trace demo.costcraft BU-CONSUMER --period 2026-03
costcraft-cli compare demo.costcraft --period 2026-03 --with-version budget
costcraft-cli breakdown demo.costcraft business-units --period 2026-01 --to 2026-03 --rows object,dimension:vendor --top 5
costcraft-cli report deliver demo.costcraft --period 2026-01 --to 2026-03 --html quarter.html
costcraft-cli export demo.costcraft --period 2026-03 --xlsx march.xlsx
```

`--json` gives exact figures instead of rounded text; breakdowns and reports are rounded in both. `costcraft-cli help` lists the rest.

### With an agent

Any MCP client can start the server. It reads only from the first folder and writes proposals only to the second:

```
costcraft-cli mcp --automation-read-root models --automation-write-root proposals
```

Ledger lines and their values are withheld unless you add `--share-ledger-lines`, because the agent may run in someone else's cloud. Review what it proposes in the app, or with `costcraft-cli proposal show` and `proposal approve`.

## How it is built

| Part | Holds |
| --- | --- |
| `crates/costcraft-core` | Model, commands, calculation, breakdowns, trace. No files, no interface, no floating-point money |
| `crates/costcraft-io` | The `.costcraft` file, imports, exports, charts, proposals, templates |
| `apps/costcraft` | The desktop app, in egui |
| `apps/costcraft-cli` | The command line and the MCP server |

The [glossary](GLOSSARY.md) fixes the language, the [decision records](docs/adr) explain why it works this way, and the [measurements](docs/measurements.md) show how it does with 6 million ledger lines.

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT licence](LICENSE-MIT) at your option.

CostCraft is an independent project. It is not affiliated with or endorsed by the TBM Council or any vendor.
