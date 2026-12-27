# CostCraft

The language of a cost model: how recorded technology spend becomes the cost of the things that use it, without losing any of it on the way.

## Language

### The model

**Cost model**:
The one ordered set of tiers, cost objects and rules in a client's file. It changes over time; there are never two side by side.
_Avoid_: Project, template (a model without a client's data)

**Tier**:
One stage that cost passes through, in an order the model defines. Cost enters a tier only from the one before it, or from the ledger for the first.
_Avoid_: Layer, level, stage

**Cost object**:
Anything that can hold cost, such as a cost item, a server group, an application or a business unit. It belongs to exactly one tier; elsewhere it is referred to, never duplicated.
_Avoid_: Entity, node, cost centre (one possible kind of cost object)

**Pass-through object**:
A cost object that only carries cost to the next tier when the tier it sits in does not apply, such as office rent crossing the applications tier. It is declared as such and is neither a real member of the tier nor unallocated cost.
_Avoid_: Dummy object, "Other"

**Hierarchy**:
A grouping of the cost objects of one tier under parents. Only the lowest objects hold cost; a parent is the sum of its children.
_Avoid_: Tree, roll-up

### Recorded cost

**Source**:
Where ledger lines or metrics come from, such as a general ledger export or a cloud bill.
_Avoid_: Connector, feed

**Ledger line**:
One recorded cost as it arrived from a source. It is never split or altered; its cost is what gets divided.
_Avoid_: Transaction, record, cost item

**Import**:
The ledger lines one file brought into one version and period. It is added, removed or replaced whole.
_Avoid_: Batch (outside the code), load

**Ledger total**:
The sum of all ledger lines of a version and period, including those that match nothing. Every tier reconciles to it.
_Avoid_: Grand total, model total

**Dimension**:
A property used to filter, group or select, such as vendor, tag or owner. It never holds cost. Its value may refer to a cost object.
_Avoid_: Attribute, field, tag (one possible origin of a dimension)

### Moving cost

**Assignment rule**:
Places whole ledger lines on one cost object of the first tier.
_Avoid_: Mapping, classification

**Allocation rule**:
Moves cost from cost objects to others in the next tier, or to peers in the same tier, in proportion to a driver, by fixed shares or amounts, or by following a dimension the cost carries. The rules of one cost object run in a set order, each on what the earlier ones did not claim.
_Avoid_: Distribution, split

**Claimed cost**:
The part of a cost object's cost that a rule takes on. If the rule cannot be applied, its claimed cost stays unallocated and is not offered to the next rule.
_Avoid_: Allocated cost (which has reached its targets)

**Matching dimension**:
A dimension shared by sources and targets that keeps each part of the cost among its own targets, such as a site's servers and the applications hosted there.
_Avoid_: Join key, locality

**Peer allocation**:
An allocation between two cost objects of the same tier, such as an integration platform charged to the applications that use it. It does not add to the tier's total, and peers never form a loop.
_Avoid_: Internal charge, intra-tier flow

**Metric**:
A measured quantity in a period, about one cost object (300 users of an application) or a pair of them (60 hours of a team on a project).
_Avoid_: KPI, statistic

**Driver**:
A metric in the role an allocation rule gives it: the weight by which cost is divided. A missing value is not zero: it means the weight is not known.
_Avoid_: Key, allocation base

**Unallocated cost**:
Cost that stopped before the last tier, shown where it stopped and with a reason: no match, excluded by choice, no rule, no target, unknown value, missing driver, negative driver, shares above what is available, or held back on purpose. It is part of the ledger total.
_Avoid_: Residual, leftover, unknown

**Trace**:
The path of a figure back to its ledger lines, through every rule and driver that shaped it.
_Avoid_: Audit log, lineage

### Reporting

**Breakdown**:
The cost of a tier divided by what the reader chooses, such as business unit and vendor. Like every tier it adds up to the ledger total, unless a filter says otherwise.
_Avoid_: Pivot, cube, drill-down (the act of going one level deeper)

**Report**:
A breakdown kept in the file with its name, its chart and what to hold it against. It names no periods: whoever reads it chooses them.
_Avoid_: Dashboard, view, query

### Comparing

**Period**:
The span of time that ledger lines and metrics are allocated for.
_Avoid_: Month (one possible length)

**Version**:
A set of ledger lines and metrics that runs through the model on its own, such as actuals, a budget or a forecast. All versions share the model's rules.
_Avoid_: Scenario, dataset

**Scenario**:
A set of changes laid over one version to answer a what-if question. Only a scenario can try different rules.
_Avoid_: Version, simulation

**Closed period**:
A version and period whose lines, metrics and rates can no longer change, and which keeps the model it was closed with.
_Avoid_: Locked, archived, snapshot

**Taxonomy**:
A classification applied to cost objects so that they can be compared across models. It labels them; it neither holds nor moves cost.
_Avoid_: Tier, hierarchy

**Category**:
One entry of a taxonomy.
_Avoid_: Class, type

### Working together

**Proposal**:
A set of changes prepared by an agent or a colleague, with a reason, that has no effect until the user approves it.
_Avoid_: Suggestion, scenario (which answers a question and changes nothing)

**Template**:
A model without cost objects or data, copied into a new file to start from.
_Avoid_: Cost model, library
