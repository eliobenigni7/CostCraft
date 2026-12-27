# A rule never guesses: what it cannot divide stays unallocated

Established tools hide bad input behind a plausible result: an even split when a driver is unusable, or percentages above 100 quietly rescaled. The totals still balance, so no check catches it. In CostCraft, claimed cost that a rule cannot divide as written does not move. It stays unallocated with the reason, and is not passed to the next rule. A bad driver or excessive shares stop everything the rule claimed; an unknown value or a site with no targets stops only the cost concerned.

This covers a negative driver value, drivers that are all zero or missing, fixed shares or amounts above what is available, no matching target, and a followed dimension whose value names no cost object.

## Considered options

- **Fall back or rescale, with a warning.** More cost reaches the last tier, but by a criterion nobody chose.
- **Stop when any driver value is missing.** Nobody pays for a target with unknown data, but three gaps would block two hundred applications. We chose the exception: the targets with a value share the cost, and a warning stays on the rule and in the trace until the gaps are filled. A value of zero is a real value and raises no warning. Where a metric is about pairs, such as hours of a team on a project, most pairs have no value because nothing happened; a target counts as missing only when no source has a value for it.

## Consequences

- One bad value can hold back a large amount. The interface must lead from the unallocated cost to the values that need fixing.
- Shares below 100% are valid. What they leave goes to the next rule, and stays unallocated if there is none.
