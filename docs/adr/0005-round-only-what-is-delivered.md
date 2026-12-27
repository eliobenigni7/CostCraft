# Round to cents only in what is delivered

Cloud lines arrive with ten or more decimals, and cost is broken down into many small parts. Rounding at every step would distort them: ten thousand amounts of about 0.014, each split three ways, add up to 142.85 but come to nothing if each part is rounded to a cent. So the engine works on exact integers at a fixed scale much finer than a cent, and rounds only the figures in reports, exports and invoices.

Leftover units, inside the engine and in delivered figures, go to the largest remainders, with ties broken by a stable order. A negative amount is divided as its positive mirror, so an invoice and its credit note cancel exactly when they share the same drivers.

## Considered options

- **Whole cents at every step.** Every step can be checked with a calculator, at the price of the distortion above.
- **Give the difference to the largest figure, or to a "Rounding" line.** Simpler to describe, but one figure may absorb many cents, or every table gains a line.

## Consequences

- In a delivered table the total is rounded first and its parts are then made to add up. No figure moves by a full cent, but the same figure can differ by one cent between two tables.
- The number of decimals is still open. It depends on whether amounts fit the storage type at the target scale.
