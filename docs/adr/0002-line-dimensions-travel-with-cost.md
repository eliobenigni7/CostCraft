# The dimensions of a ledger line travel with its cost

A ledger line is assigned whole to one object of the first tier, and its cost then moves tier by tier. A cloud line tagged "CRM" would lose that fact as soon as it joined a larger cost object, and a driver would have to estimate what the source already stated. So cost keeps the dimensions of its ledger line on the way, and an allocation rule may follow them instead of using a driver.

## Considered options

- **Forget dimensions after the first tier.** Much lighter to compute, but keeping direct costs direct would need many narrow objects such as "Cloud for CRM".
- **Split lines before they enter the model.** The criteria for dividing cost would then live in two places, data preparation and rules.

## Consequences

- A cost object holds cost broken down by dimension value, not one number. To bound this, only dimensions that some rule uses are carried.
- The number of combinations drives time and memory. It must be part of the storage and memory measurements.
