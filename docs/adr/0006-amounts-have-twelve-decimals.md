# Amounts are whole numbers of 10⁻¹² in 128 bits

[ADR 0005](0005-round-only-what-is-delivered.md) left the scale open. Real cloud bills carry up to eleven decimals, so every amount, driver value and rate is a 128-bit integer counting units of 10⁻¹². A single value may be at most 10¹⁵, which keeps the sum of any ledger we can open far inside the type. Products are computed through 256 bits, so dividing never loses a unit.

Charges and credits are kept in separate cells inside the engine. Within a cell every amount has the same sign, so a line's share of a figure is always a share of like with like, and an invoice and its credit note divide into exact opposites.

## Considered options

- **64-bit integers.** Half the memory, but 10⁹ units at nine decimals is too small for a large company in yen or rupiah.
- **Exact fractions.** No rounding at all, but denominators grow at every tier and results stop being comparable at a glance.
- **Net charges against credits first.** Fewer cells, but a cell worth nothing could hide a thousand on each side, and its trace would divide by zero.

## Consequences

- Imported values with more than twelve decimals are rounded there, and the import says how many.
- A fixed amount may exceed the balance by the few 10⁻¹² that earlier divisions left behind; it then takes the whole balance instead of being refused.
- Tables can always show charges and credits apart, which exposes errors that cancel in a net total.
