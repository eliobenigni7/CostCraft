# The file is a ZIP of JSON and CSV parts

A `.costcraft` file is a ZIP package: JSON for the model, one CSV part per import and month for the ledger, one for the metrics. Research had shortlisted Parquet, an encoding of our own and SQLite. Deflated CSV needs none of them: it uses crates we already need for importing, has no format of ours to maintain, and the user can read their own file without CostCraft.

Ledger parts never change once written, so a save copies them as they are and compresses only what is new. The package is written beside the old file and renamed into place. A save is refused if the file on disk is no longer the one that was opened.

Results are not stored. They are recalculated, because a figure without its path cannot be traced.

Undo covers every change of the session, imports included. The state is made of shared immutable parts, so an undo step costs little. The journal of who changed what is stored; undo steps are not.

## Considered options

- **Parquet parts.** Smaller and faster to scan, but with a large dependency tree and known panics on damaged files.
- **SQLite as the file.** Saves in place, but in C, larger, and unreadable to the user.

## Consequences

- Opening reads every line into memory. Measured figures are in [measurements](../measurements.md); if they stop being acceptable, the parts can be read by month on demand without changing the format.
- A newer format version is refused, never opened in part.
