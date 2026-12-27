# How established costing tools allocate, and where they fail

Research for [issue #6](https://github.com/eliobenigni7/CostCraft/issues/6), December 2026. Public documentation only, paraphrased. Conclusions marked *(inference)* are ours, not a source's.

## Answer

All the tools share one calculation: a target receives the source amount times its driver value, divided by the sum of drivers over the matched targets. They differ at the edges, and that is where they fail.

- **Fallbacks.** One tool turns an unusable driver into an even split. Another turns percentages above 100 into proportions. The total still balances, so a balance check misses it.
- **Too much or too little leaves the source.** Fixed target amounts can pull out more than the source holds. Missing drivers leave cost behind, or send it all to the remaining targets.
- **Mixed-sign drivers.** The denominator shrinks and shares explode. Tools variously reject, warn, rescale or proceed.
- **Loops.** Step-down results depend on order. Iterative methods can stop early with cost still held.
- **Cents.** The usual fix puts the difference on the largest share. Discarding it is also offered, and in Essbase that is the default.

We found no product that documents one consistent rule for all of these cases.

## Findings by behaviour

### Direct, driver-based and activity-based

- IBM TBM Studio distinguishes one-to-one assignment, shared cost split by a driver, and activity-based costing. It suggests reserving the last for the costliest or most critical services ([IBM](https://www.ibm.com/docs/en/apptio-gov/tbm-studio/saas?topic=fundementals-cost-allocation-methodologies)).
- US Cost Accounting Standards rank the measures: resources consumed, then output, then a surrogate for the service received ([48 CFR 9904.418-50](https://www.law.cornell.edu/cfr/text/48/9904.418-50)).
- FinOps practice names proportional, even and fixed splits, and accepts budgeting some shared cost centrally instead ([FinOps Foundation](https://www.finops.org/framework/capabilities/allocation)).

### Matching sources to targets

- TBM Studio matches on shared column values, so a source row reaches only targets with the same key. With no key, all target rows take part ([IBM](https://www.ibm.com/docs/en/SSTN0OY/new-uc-howtoguides-build-cost-model/setup-sa.html)).
- Oracle looks the driver up at the destination by default; a fixed location can override it ([Oracle](https://docs.oracle.com/en/cloud/saas/enterprise-profitability-cost-management-cloud/pcmpl/defining_an_allocation_rule_driver_20.html)).

### Order, step-down, reciprocal and iterative

- The direct method ignores services between support centres. Step-down recognises them in one direction, and its result depends on who goes first. Reciprocal recognises them fully by solving simultaneous equations ([MIT course notes](https://ocw.mit.edu/courses/15-521-management-accounting-and-control-spring-2003/af10961dd5e80e884f2d2115a4dca88b_web_class9.pdf), [Denison, open textbook](https://iastate.pressbooks.pub/isudp-2025-202/?p=216)).
- US Medicare rules fix the order: the centre serving the most others, while receiving from the fewest, goes first and is then closed. A two-pass variant keeps centres open for the first pass ([42 CFR 413.24(d)](https://www.govinfo.gov/content/pkg/CFR-2023-title42-vol2/pdf/CFR-2023-title42-vol2-part413.pdf)).
- SAP iterates only if asked, until senders are cleared or keep a set percentage ([SAP](https://help.sap.com/saphelp_470/helpdata/EN/66/bc701243c211d182b30000e829fbfe/content.htm)). SAP training material says a small remainder can stay ([SAP Learning](https://learning.sap.com/courses/profitability-analysis-in-sap-s-4hana/processing-cost-allocations)).
- JD Edwards stops at a residual balance or a maximum number of passes, whichever comes first ([Oracle](https://docs.oracle.com/en/applications/jd-edwards/financials/9.2/eoaac/understanding-the-maximum-iteration-threshold.html)).
- Hyperion Profitability supports two-way loops only, not A to B to C to A ([Oracle](https://docs.oracle.com/en/applications/enterprise-performance-management/11.2/hpmuu/types_of_assignments.html)). AWS avoids loops by forbidding a split source from also being a target ([AWS](https://docs.aws.amazon.com/awsaccountbilling/latest/aboutv2/splitcharge-cost-categories.html)).
- Azure runs rules in creation order. A second rule on an emptied source does nothing ([Microsoft](https://learn.microsoft.com/en-us/azure/cost-management-billing/costs/allocate-costs)).

### Missing and zero drivers

- TBM Studio's methodology page says a target's missing driver leaves cost unallocated in the source, and that non-numeric drivers make the allocation fail ([IBM](https://www.ibm.com/docs/en/apptio-gov/tbm-studio/saas?topic=fundementals-cost-allocation-methodologies)). Its setup page says non-numeric or all-zero drivers produce an **even split** ([IBM](https://www.ibm.com/docs/en/SSTN0OY/new-uc-howtoguides-build-cost-model/setup-sa.html)). The two pages conflict on non-numeric values.
- In Oracle's cloud product a destination without a driver simply receives nothing ([Oracle](https://docs.oracle.com/en/cloud/saas/enterprise-profitability-cost-management-cloud/pcmpl/creating_an_allocation_rule_definition_20.html)). The others then absorb its share *(inference)*. If no driver data is found at all, the rule produces no result; a separate report helps diagnose it ([Oracle](https://docs.oracle.com/en/cloud/saas/enterprise-profitability-cost-management-cloud/pcmpl/running_a_rule_data_validation_report.html)).
- Essbase makes it explicit: when the drivers sum to zero, skip that amount or cancel the run ([Oracle](https://docs.oracle.com/en/database/other-databases/essbase/21/essdm/custom-allocations-aggregate-storage-cubes.html)).
- Azure gives nothing to a target that has no cost of its own ([Microsoft](https://learn.microsoft.com/en-us/azure/cost-management-billing/costs/allocate-costs)).

### Negative drivers

- TBM Studio fails the allocation ([IBM](https://www.ibm.com/docs/en/SSTN0OY/new-uc-howtoguides-build-cost-model/setup-sa.html)). Oracle advises against negatives because mixed signs inflate or deflate results ([Oracle](https://docs.oracle.com/en/applications/enterprise-performance-management/11.2/hpmaa/avoid_using_negative_driver_data_values.html)).
- Our example: 1,000 over drivers of 60 and −50 gives 6,000 and −5,000. It balances and is useless.
- Classic SAP offers six treatments per segment: leave as is, absolute value, set to zero, and three that shift all factors. It warns that untreated mixed signs can stop iteration converging ([SAP](https://help.sap.com/saphelp_470/helpdata/EN/66/bc702c43c211d182b30000e829fbfe/content.htm)).
- Essbase uses the negative by default; alternatives depend on the method and include skip, zero, absolute value and cancel ([Oracle](https://docs.oracle.com/en/database/other-databases/essbase/21/essdm/custom-allocations-aggregate-storage-cubes.html)).

### Credit notes and negative costs

This is thinly documented. A negative cost over positive drivers is harmless arithmetically: the signs flip *(inference)*. The hazards are elsewhere:

- When the driver is itself a cost, credits become negative drivers *(inference)*.
- Net reporting hides errors. An IBM community article shows that a negative unallocated figure can mean over-allocated cost or under-allocated credit ([IBM Community](https://community.ibm.com/community/user/blogs/apptio-community-member/2022/10/13/tips-tricks-absorption-analysis-computing-overunder-allocations-from-cost-source-to-model-end-point-objects-eg-applicationsbusiness-cost-centers)). Opposite errors can cancel in a total *(inference)*.

### Fixed amounts and percentages that do not add up

| Case | Behaviour seen |
|---|---|
| Below 100% | Stays on the sender (classic [SAP](https://help.sap.com/saphelp_46c/helpdata/en/5c/554f392f417c7ce10000000a114084/content.htm)); refused (SAP's [newer app](https://userapps.support.sap.com/sap/support/knowledge/en/3660191), [Azure](https://learn.microsoft.com/en-us/azure/cost-management-billing/costs/allocate-costs)); becomes idle cost if enabled ([Hyperion](https://docs.oracle.com/en/applications/enterprise-performance-management/11.2/hpmuu/predefined_driver_formulas.html)) |
| Above 100% | Refused (SAP, Azure); treated as proportions ([Hyperion](https://docs.oracle.com/en/applications/enterprise-performance-management/11.2/hpmuu/predefined_driver_formulas.html)) |
| Fixed amounts below the source | Remainder stays in the source ([IBM Community](https://community.ibm.com/community/user/viewdocument/standard-value-allocations?CommunityKey=44bcb0d2-5ce6-4504-89eb-019253d3b5d8&tab=librarydocuments)) |
| Fixed amounts above the source | Targets still get the full amount, so the source is over-allocated (same article); classic SAP also ignores the sender's balance ([SAP](https://help.sap.com/saphelp_46c/helpdata/en/62/324e3938092c7ee10000000a114084/content.htm)) |

### Rounding and residuals

- Hyperion's ledger model rounds to a set precision, seven decimals by default, and adds the difference to the largest allocated value ([Oracle](https://docs.oracle.com/en/applications/enterprise-performance-management/11.2/hpmuu/controlling_the_allocation_rounding_precision.html)).
- Essbase does not round by default. If rounding is on, the difference is discarded unless sent to the highest, lowest or a named member; ties go to the first ([Oracle](https://docs.oracle.com/en/database/other-databases/essbase/21/esscq/allocate.html)).
- Granularity matters. SAP's Business ByDesign rounds each posting, so a 60/40 split can miss the expected total by a unit; SAP calls this correct ([SAP](https://userapps.support.sap.com/sap/support/knowledge/en/3010629)).
- The largest-remainder method rounds every share down, then gives leftover units to the largest fractions. It has a known flaw: raising the total can lower one share ([Janson and Linusson](https://arxiv.org/pdf/1104.2137)).

### Effective dates and reruns

- Dynamics 365 policies apply from an accounting date, and newer versions expire older ones ([Microsoft](https://learn.microsoft.com/en-us/dynamics365/finance/cost-accounting/tasks/create-assign-cost-allocation-policy-cost-control-unit)). Each run is kept as a version for comparison ([Microsoft](https://learn.microsoft.com/en-us/dynamics365/finance/cost-accounting/overhead-calculation)).
- Classic SAP treats the same cycle name with another start date as a separate object ([SAP](https://help.sap.com/saphelp_46c/helpdata/en/5b/d224ad43c611d182b30000e829fbfe/content.htm)).
- An IBM community article describes a date formula used as a filter to switch allocations ([IBM Community](https://community.ibm.com/community/user/apptio/viewdocument/date-based-allocation?CommunityKey=4100dfb8-fc23-4203-83c7-019253cf7c0b&tab=librarydocuments)).
- Azure calculates suggested percentages once, then freezes them until someone edits the rule ([Microsoft](https://learn.microsoft.com/en-us/azure/cost-management-billing/costs/allocate-costs)).
- SAP can allocate year to date and post only the change. Earlier periods stay untouched, but reversing one means reversing all later ones ([SAP](https://help.sap.com/saphelp_46c/helpdata/ja/a8/20ec394819791de10000000a11402f/content.htm)).

### Showing unallocated cost and tracing

- Oracle's balancing grid is the clearest model found: per rule, it shows input, in, out, remainder and a running remainder, with a balance that should equal input ([Oracle](https://docs.oracle.com/en/cloud/saas/profit-cost-cloud/pcmad/viewing_the_rule_balancing_task_area.html)). Loaded input is never altered by rules ([Oracle](https://docs.oracle.com/en/cloud/saas/enterprise-profitability-cost-management-cloud/pcmpl/pcm_balance_example.html)).
- Dynamics 365 writes a negative entry at the source and positive entries at targets for every step ([Microsoft](https://learn.microsoft.com/en-us/dynamics365/finance/cost-accounting/overhead-calculation)). Azure exports the pair with the rule's name ([Microsoft](https://learn.microsoft.com/en-us/azure/cost-management-billing/costs/allocate-costs)).
- FOCUS, the open billing format, requires split rows to sum to the original charge ([FOCUS 1.4](https://focus.finops.org/docs/specification/v1-4/attributes/data-generator-calculated-split-cost-allocation-handling/)).

## Comparison

"n/d" means not found in the pages read, not that the product lacks it. Links are above.

| | IBM TBM Studio | SAP | Oracle (product named) | Dynamics 365 Finance | Azure rules |
|---|---|---|---|---|---|
| Loops | n/d | Optional iteration | Two-way only (Hyperion); pass limit (JD Edwards) | Reciprocal, iterates in its own order | Creation order, no iteration described |
| Missing driver | Cost stays in source | n/d | Target gets nothing (cloud) | n/d | Target without cost gets nothing |
| Drivers sum to zero | Even split | n/d | Skip or cancel (Essbase) | n/d | n/d |
| Negative driver | Fails | Six treatments (classic) | Advised against (Hyperion); used by default (Essbase) | n/d | n/d |
| Percentages not 100 | n/d | Below: kept (classic) or refused (new) | Below: idle cost; above: proportions (Hyperion) | n/d | Refused |
| Residual cents | n/d | Per posting (ByDesign) | Largest share (Hyperion); discard or choose (Essbase) | n/d | Whole percentages only |
| Effective dates | Filter formula (community) | Start date per cycle | Rules held per [point of view](https://docs.oracle.com/en/cloud/saas/enterprise-performance-management-common/tsepm/pcm_maintain_optimized_calc_rule_growth.html) (cloud) | Valid-from date | Edit in place |
| Unallocated view | Computed in a report (community) | Sender balance | Remainder per rule (cloud) | Object balance | n/d |

## Worked examples

Both were checked by script with exact fractions.

### Step-down against reciprocal

Network costs 75,000 and Identity 60,000. Network serves Identity 25%, Sales 45%, Plant 30%. Identity serves Network 40%, Sales 10%, Plant 50%.

| Method | Sales | Plant | Total |
|---|---:|---:|---:|
| Direct | 55,000 | 80,000 | 135,000 |
| Step-down, Network first | 46,875 | 88,125 | 135,000 |
| Step-down, Identity first | 65,400 | 69,600 | 135,000 |
| Reciprocal | 58,250 | 76,750 | 135,000 |

Reciprocal solves N = 75,000 + 0.40 I and I = 60,000 + 0.25 N, giving N = 110,000 and I = 87,500.

- Order alone moves 18,525 between consumers, yet every row balances. A balance check cannot detect a poor order.
- N and I add up to 197,500, more than the real 135,000, because cost passing round the loop is counted at each stop. A report must not sum them.
- Iterating instead leaves 427.50 still held after 5 passes and 1.35 after 10. It drops below one cent at pass 15.

### Residual cents

| Amount, drivers | Each share rounded | Largest remainder, ties to first |
|---|---|---|
| 10.00 over 1, 1, 1 | 3.33, 3.33, 3.33 = **9.99** | 3.34, 3.33, 3.33 |
| 100.00 over 3, 3, 1 | 42.86, 42.86, 14.29 = **100.01** | 42.86, 42.86, 14.28 |
| −10.00 over 1, 1, 1 | −3.33, −3.33, −3.33 = **−9.99** | −3.33, −3.33, −3.34 |

- **Credit notes may not cancel.** Rounding down a negative goes away from zero, so the last row puts the odd cent on a different target. Invoice plus credit leaves +0.01 and −0.01. Allocating the absolute amount and restoring the sign avoids this.
- **Fixed tie-breaks accumulate.** Three separate lines of 10.00 give 10.02, 9.99, 9.99. Allocated as one 30.00 pool they give 10.00 each.
- **Shares can move backwards.** Over drivers 6, 6, 2, an amount of 0.10 gives 0.04, 0.04, 0.02, but 0.11 gives 0.05, 0.05, 0.01.

## Behaviours CostCraft must take a position on

Options seen in practice, or following from the examples; no decision implied.

1. **Loops between cost objects.** Forbid; step-down in a declared or derived order; two-way only; iterate; solve exactly.
2. **When iteration stops, if used.** Residual threshold; pass limit; error on non-convergence. Where does cost still held appear?
3. **Rule order.** Explicit sequence; creation order; derived from the graph. Can two rules draw on one source?
4. **Unmatched source rows.** Unallocated; error; default target; spread to all.
5. **Target with a missing driver.** Exclude and let others absorb; hold its share as unallocated; treat as zero; error.
6. **Drivers that sum to zero.** Unallocated; even split; skip; cancel the run.
7. **Non-numeric or blank drivers.** Reject at import; treat as missing; fall back.
8. **Negative drivers.** Reject; allow only when all signs agree; zero; absolute value; shift; use as is.
9. **Negative costs and credit notes.** Same rule as the original line; separate rule; net first or keep gross. Must a full credit cancel to the cent?
10. **Percentages below 100.** Unallocated; labelled idle capacity; refuse; rescale.
11. **Percentages above 100.** Refuse; rescale with a warning; allow over-allocation.
12. **Fixed amounts above the source.** Refuse; cap in order; scale down; allow a negative remainder.
13. **Residual cents.** Largest share; largest remainder; named target; smallest share; discard. With what stable tie-break?
14. **Where rounding happens.** Per source line, per pool or only at the end; at currency precision or finer. Lines and totals cannot both be ideal.
15. **Effective dates.** Dated rules; a model per period; edit in place. May validity change inside a period?
16. **Driver period.** Same period; earlier period; year to date; frozen percentages.
17. **Changes to closed periods.** Recalculate; post a catch-up; block. Are earlier runs kept?
18. **Meaning of unallocated.** One figure, or separate reasons: no match, no driver, kept on purpose, rounding.
19. **Netting in checks.** Net only, or also positive and negative amounts separately.
20. **Trace depth.** Rule and object; paired entries; source line. How is one line traced through a loop?

## Not confirmed

- How TBM Studio handles loops, rounding, or source rows without a match, and which of its two statements on non-numeric drivers is current.
- How current SAP S/4HANA treats negative factors, zero drivers and rounding differences. The detailed SAP pages cited are for classic releases, and the support notes were readable only as previews.
- What Oracle's cloud product does with a negative or zero driver total, and where its rounding difference goes. The Oracle evidence spans several products and should not be read as one behaviour.
- Rounding, tolerance and pass limits in Dynamics 365.
- Any vendor's explicit rule for credit notes, or for tracing one source line through a reciprocal loop.
- Community articles are weaker evidence than product documentation. Nothing was tested in a running product.
