# An import asks instead of guessing, and is all or nothing

`1.234` is one thousand in Milan and one and a bit in London; 03/04 is March or April. CostCraft inspects a file and proposes how to read it, but lists what the file does not settle, and the answers are saved as the source's profile. Next month the same profile reads the same source without questions.

An import is applied whole or not at all. Rows that cannot be read are listed with their row number and reason. The user may leave them out, and the import then records which ones. A control total, if given, must match exactly.

Ledger lines never change after import. A correction is a new import that replaces the earlier ones of the same source and period, as one undoable change. Importing the same file twice into a version is refused by its hash.

## Considered options

- **Import what can be read and warn.** Faster, but a warning is easily missed and the ledger total would be quietly wrong.
- **Detect silently.** Works most of the time; the exceptions are off by a factor of a thousand.

## Consequences

- Similar lines are not reported as duplicates: two identical charges in a month are normal. Only repeated files are caught.
- Limits are stated and enforced before memory is used: file size, columns, rows and cell length.
