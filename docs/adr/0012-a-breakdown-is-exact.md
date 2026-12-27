# A breakdown is exact, and a report is a question kept in the file

Fixed tables cannot answer "what does each business unit pay to each vendor, against the budget". The usual way out is to export the figures to a BI tool, where they lose their rules, their unallocated cost and the way back to the ledger. So CostCraft answers such questions itself, about any tier, by any mix of cost objects, earlier tiers the cost came through, dimensions of the ledger lines, categories, periods and reasons.

No rule may have read the vendor, so the engine does not know which part of a business unit is whose. The breakdown carries it forward: every cost object holds a mix of ledger lines, and whatever leaves it takes the same mix along, in proportion. Each move draws from what is still there instead of multiplying percentages, so both sides stay exact: a business unit costs what every other table says, and a vendor adds up to its ledger lines.

A report is a breakdown saved with a name, a chart and something to compare it with. It holds no figures and no periods. The app, the page, the workbook, the CSV file, the command line and an agent all show the same rounded answer.

## Considered options

- **Export to a BI tool.** Its charts are richer, but nothing there reconciles, and client data leaves the computer.
- **Keep every dimension while calculating.** One pass answers all questions, but time and memory grow with combinations nobody asked for ([ADR 0002](0002-line-dimensions-travel-with-cost.md)).
- **Trace every figure back and add up its lines.** It needs no new method, but a table is thousands of traces.

## Consequences

- When no rule separates two vendors, saying what a unit pays to each is a statement of proportion, as a trace is, not a record of use.
- A breakdown is rounded from the outside in ([ADR 0005](0005-round-only-what-is-delivered.md)): a figure does not change when it is broken down further, but it can differ by one cent from the same figure in another table. What rounding took from a row in one column is given back in the next, so its total does not drift.
- A comparison with other months cannot also break down or filter by time: no month would have a figure on both sides, and everything would look like change. It is refused.
- The rest beyond the largest members is added together and always shown, and so is unallocated cost, unless a filter leaves it out. The page and the workbook print the filters.
- A saved report may name something that was removed since. It stays, says why it cannot be read, and holds nothing else back.
- Filters may quote ledger values, so templates carry no reports, and an agent sees neither those values nor breakdowns by a dimension of the lines unless the user shares them ([ADR 0010](0010-agents-propose-people-approve.md)).
- The page has no scripts, so it can be mailed and opened anywhere, but it cannot be filtered. In the workbook, only reports with one level of rows have a chart.
