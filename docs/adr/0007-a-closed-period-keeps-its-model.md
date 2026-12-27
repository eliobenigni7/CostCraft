# A closed period keeps the model it was closed with

The period is a calendar month; the fiscal year is a starting month in the settings. Rules carry optional first and last periods. When a version and period are closed, their ledger lines, metrics and rates can no longer change, and a copy of the model is stored with them. A closed period always runs through that copy, so an earlier result can be reproduced whatever happens to the model later. Reopening is explicit, recorded in the journal, and brings the period back to the current model.

A line that arrives after closing goes to an open period, or the period is reopened: CostCraft does not post corrections on its own.

Every model has one reporting currency. Rates are entered per version, period and currency, so a budget keeps its budget rates. A currency without a rate refuses the calculation, because the ledger total itself would be unknown. The reporting currency is fixed once the file holds ledger lines, rates or closed periods, since rates and fixed amounts were entered against it.

A driver uses the values of the same version and period. Carrying last month's values forward is a visible copy, not a fallback ([ADR 0003](0003-a-rule-never-guesses.md)).

## Considered options

- **Date every object and hierarchy.** Full history in one model, at the price of dates on every screen. The copy at closing answers the same question.
- **Store the results at closing.** Fast to read, but a stored figure cannot be traced or checked. The engine is deterministic, so the inputs are enough.

## Consequences

- Each closing adds a copy of the model to the file. A model is small next to its ledger.
- Reports over several months may cross a change of tiers or objects. They add up by id, group by the newest model, and state apart the cost of periods whose model had no such tier.
