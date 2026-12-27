# Peer allocations may not form a loop

Two applications can serve each other, and accounting has an exact method for it: solve the reciprocal charges as simultaneous equations. We refuse the loop instead, show its full path, and let the analyst pick the prevailing direction. A consultant has to explain every figure to a client, and every figure must trace back to ledger lines; through a loop, a line's share is the limit of an endless series.

## Considered options

- **Solve reciprocal charges exactly.** The fairest result, but hard to explain and to trace.
- **Step down in a declared order.** Common, but the order alone moves the result: 18,525 out of 135,000 in the [research example](https://github.com/eliobenigni7/CostCraft/blob/research/allocation-practice/docs/research/allocation-practice.md).

## Consequences

- The engine derives the order of cost objects from the allocations: an object passes cost on only after it has received everything from its peers. Users order only the rules of one object.
- The cost of an object is net: what arrived, plus what peers passed to it, minus what it passed to peers. Its trace explains that net figure; what arrived can be traced on its own.
- Models that need reciprocal charges are not served. Adding them later would change the meaning of the trace.
