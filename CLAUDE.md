# CLAUDE.md

CostCraft is an offline, native Rust desktop workbench for technology cost management. Documentation, identifiers and issues are in English.

This repository is public. Never commit or post client data, real ledger extracts, or text from the TBM Council taxonomy.

## Code

- `crates/costcraft-core`: model, commands, engine, trace. No I/O, no UI, no floating-point money.
- `crates/costcraft-io`: the native file, imports, exports, proposals, templates, the synthetic sample.
- `apps/costcraft`: the egui desktop app. `apps/costcraft-cli`: the CLI and the MCP server.

Every change to a document is a `Command` applied through `Document::apply`. Calculation rules live in the engine only, and follow `docs/adr/`.

Check before handing over:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Agent skills

### Issue tracker

Issues live in GitHub Issues for `eliobenigni7/CostCraft`; external PRs are not a request surface. See `docs/agents/issue-tracker.md`.

### Domain docs

Single-context: `GLOSSARY.md` and `docs/adr/` at the repo root, created when the first term or decision is recorded. See `docs/agents/domain.md`.
