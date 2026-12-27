# Measurements

Taken on 27 December 2026 with release builds on Windows 11, AMD Ryzen 5 5600X, 16 GB of memory. One run each: read them as orders of magnitude.

## A year of 500,000 lines a month

The synthetic sample (60 cost objects, 26 allocation rules, four tiers) with 6 million ledger lines in twelve months. Each row is one run of `costcraft-cli`, so it includes opening the file.

| Step | Time | Peak memory |
| --- | --- | --- |
| Open | 1.2 s | 1.2 GB |
| Import one more month (47 MB of CSV) and save | 2.7 to 3.5 s | 0.3 to 1.0 GB |
| Calculate and reconcile one month | 1.3 s | 1.2 GB |
| Calculate and reconcile the whole year | 1.6 s | 1.2 GB |
| Trace a business unit to its lines, one month | 1.3 s | 1.2 GB |
| Trace a business unit to its lines, whole year | 2.1 s | 1.2 GB |
| Deliver one month as a workbook | 1.3 s | 1.2 GB |
| Break the year down by business unit and month | 1.9 s | 1.2 GB |
| Break the year down by business unit, vendor and month | 1.7 s | 1.2 GB |
| Break the year down by the cost item, tower and application it came through | 1.6 s | 1.2 GB |
| Break one month down by line description, 500,000 different ones | 4.4 s | 1.3 GB |
| Break the year down by line description, 6 million different ones | 17 s | 2.2 GB |

The file is 71 MB. A save reads the parts it copies to check them, so its time grows with the file. A breakdown costs a few tenths of a second on top of the calculation ([ADR 0012](adr/0012-a-breakdown-is-exact.md)), unless it tells apart nearly every line.

## What drives the engine

Time and memory follow the number of combinations of dimension values that cost must keep ([ADR 0002](adr/0002-line-dimensions-travel-with-cost.md)), not the number of lines. One month of 500,000 lines, 60 cost items, 40 towers, 250 applications and 30 business units:

| Rules read | Cells | Flows | Calculate | Trace | Peak memory |
| --- | --- | --- | --- | --- | --- |
| application tag, 12 sites | 262,000 | 3.4 million | 0.6 s | 0.2 s | 334 MB |
| application tag, 100 sites | 783,000 | 6.4 million | 1.5 s | 0.4 s | 664 MB |
| the first, plus 300 vendors | 1,255,000 | 9.8 million | 2.5 s | 1.1 s | 1.3 GB |
| the first, plus 3,000 vendors | 2,019,000 | 11.6 million | 5.0 s | 1.4 s | 1.4 GB |

Above 40 million flows the engine refuses and names the rule, instead of running out of memory.

## Repeat them

```
cargo run --release -p costcraft-core --example scale -- lines=500000 sites=12
cargo run --release -p costcraft-core --example scale -- lines=500000 sites=12 carry=vendor vendors=3000
cargo run --release -p costcraft-cli -- sample big.costcraft --lines 500000
```
