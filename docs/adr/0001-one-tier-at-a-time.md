# Cost moves one tier at a time, with declared pass-through objects

Each model defines its own ordered tiers. An allocation rule may send cost only to the next tier or to peers in the same tier, never past a tier. Cost that does not concern a tier, such as office rent in the applications tier, crosses it on an object declared as pass-through. We chose this so that every tier accounts for the whole ledger: cost that arrived at the tier, plus cost left unallocated before it, equals the ledger total.

## Considered options

- **Let a rule reach any later tier.** No carrier objects, but a tier's total would then leave out whatever went past it.
- **Use an ordinary cost object as the carrier.** No new concept, but it would distort counts and averages of the real objects.

## Consequences

- Reports and unit costs leave pass-through objects out of counts and averages, and still show their cost.
- Peer allocations move cost inside a tier, so a tier's total counts only what arrives from the tier before. Peer allocations may not form a loop ([ADR 0004](0004-no-loops-between-peers.md)).
