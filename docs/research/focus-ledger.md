# What FOCUS requires of the cost ledger

Research for [issue #7](https://github.com/eliobenigni7/CostCraft/issues/7). Checked on 2026-12-27 against FOCUS 1.5. Items marked **Inference** are conclusions for CostCraft, not statements by the source.

## Answer

FOCUS 1.5 is the current version. The ledger can take aggregated FOCUS data and reconcile it with the invoice if it has these ten properties:

1. **Four cost measures per line, side by side**: billed, effective, list, contracted. Billed and effective are always present; list and contracted can be "unknown", which is not zero.
2. **Exact signed decimals at source precision.** No rounding to cents on import or in aggregation.
3. **Two independent periods**: billing period and charge period, each a UTC start (inclusive) and end (exclusive).
4. **A currency on every amount.** Billing currency applies to the four measures. An optional pricing-currency amount sits beside them and may be in a non-ISO unit such as credits.
5. **Charge category and correction flag** as fields, with negative amounts allowed in any category.
6. **Invoice identity**: issuer, billing account, invoice ID and invoice line ID. The two IDs are nullable and can arrive later.
7. **Commitment identity**: commitment ID and used/unused status.
8. **Import batches with a scope** (source, billing period, FOCUS version) that can either replace or append to earlier ones, keeping the superseded batch.
9. **Source row count and source reference on each aggregated line.** The count feeds the official reconciliation tolerance.
10. **Invoice totals and period status held separately from cost lines**, so tax and rounding differences are shown and not forced into the costs.

Extra provider columns and tags need an open key-value area, not fixed fields.

## Status, licence, versioning

- Version 1.5 was [ratified on 2026-12-03](https://focus.finops.org/focus-1-5-release-scope/) and [released the same day](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/releases/tag/v1.5). Version 1.4 was [released on 2026-06-04](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/releases/tag/v1.4). Version 1.6 is [planned for June 2027](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/RELEASE-PLANNING.md).
- Version 1.5 [removes or renames no column](https://focus.finops.org/focus-1-5-release-scope/). Its new SKU Price dataset is a preview and can be ignored here.
- Version 1.4 matters most to the ledger. It [added the Invoice Detail and Billing Period datasets, and removed `ProviderName` and `PublisherName`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/CHANGELOG.md).
- Version numbers are [not strictly a compatibility signal](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/guidelines/contributors/spec-change-guidelines.md). A deprecated column stays for at least one release. **Inference:** map columns per version at the import edge and record the version on the batch.
- The specification is [CC BY 4.0, with a W3C-mode patent policy](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/license.md). The [sample data](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS-Sample-Data/blob/HEAD/license.md) is also CC BY 4.0, and the [validator](https://github.com/finopsfoundation/focus_validator) is MIT. **Inference:** copied specification text or sample rows need attribution.

## Findings

### The four costs

- [Billed cost](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/billedcost.md) is what the issuer invoices. It is the only measure that reconciles. It is 0 on usage fully covered by a commitment.
- [Effective cost](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/effectivecost.md) is the accrual view. It is 0 on the covering purchase, and the covered usage carries the amortised share. The two measures may differ within a billing period.
- [List](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/listcost.md) and [contracted](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/contractedcost.md) cost exist to measure savings. Summing them over both a commitment purchase and the usage it covers counts twice.
- **Inference:** a model run must name its measure. Amortisation arrives already computed, so the ledger needs no amortisation engine for FOCUS data.

### Categories, credits, corrections

- [`ChargeCategory`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/chargecategory.md) is one of Usage, Purchase, Tax, Credit, Adjustment. All five can be positive or negative, and refunds stay in their original category.
- [`ChargeClass`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/chargeclass.md) says "Correction" only when the row corrects a *closed* billing period. Changes to an open period carry no flag.
- Corrections come in [three styles](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/attributes/correction_handling.md): replacement (a full new snapshot), delta, and ledger (reversal plus re-entry). A generator may [replace open periods and append to closed ones](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/attributes/delivery_handling.md). This is why property 8 needs both modes.
- The specification says replacement [lacks inherent auditability](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/attributes/correction_handling.md). CostCraft must keep old batches itself if it wants to explain a changed figure.
- [The Cost and Usage column list](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/dataset.md) has no pointer from a correcting row to the original row. Invoice Detail has one at invoice level, [`ReferenceInvoiceId`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/invoice_detail/columns/referenceinvoiceid.md).

### Periods

- The [specification's own example](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/appendix/correction_handling_examples/closed_billing_period.md) puts a late May charge in the June billing period while its charge period stays in May. One "month" field cannot hold that.
- A period is [Open or Closed](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/billing_period/columns/billingperiodstatus.md) per issuer, and can exceptionally reopen at the customer's request.

### Precision and currency

- FOCUS [mandates no precision](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/attributes/numeric_format.md). It allows scientific notation, and even its "decimal" types refer to IEEE 754 formats.
- Exports differ. AWS types its costs as [`double`](https://docs.aws.amazon.com/cur/latest/userguide/table-dictionary-focus-1-2-aws-columns.html). Google uses [`NUMERIC`](https://docs.cloud.google.com/billing/docs/how-to/export-data-bigquery-tables/focus-export), which has [9 decimal places](https://docs.cloud.google.com/bigquery/docs/reference/standard-sql/data-types). Oracle uses [`BigDecimal`](https://docs.oracle.com/en-us/iaas/Content/Billing/Concepts/costusagereportsoverview.htm).
- In the [official 100,000-row sample](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS-Sample-Data/tree/HEAD/FOCUS-1.0), billed costs carry up to 11 decimals. Total billed is 1,426.92 USD. Rounding each row to cents first moves it by −30.86. Exact summing moves nothing (own measurement).
- **Inference:** parse CSV text straight to decimal. For binary doubles in Parquet, convert once with a documented rule. If the ledger fixes a scale, record what the conversion dropped.
- [`BillingCurrency`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/billingcurrency.md) is a national currency matching the invoice. [`PricingCurrency`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/pricingcurrency.md) may be a provider's own unit. A third, [payment currency](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/invoice_detail/columns/paymentcurrencybilledcost.md), exists only on invoice lines.

### Reconciling with the invoice

- Compare the sum of billed cost by issuer and invoice ID, then by invoice line ID if present. The [allowed difference](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/appendix/rounding_variance_tolerance.md) is the larger of 100 currency subunits and 0.5 × √rows subunits, where rows are the *original* Cost and Usage rows.
- **Inference:** above 40,000 source rows the second term wins. Counting aggregated lines instead would make the check too strict, hence property 9.
- Tax needs separate treatment. The [reference queries](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/supported_features/invoice_reconciliation.md) exclude it because Cost and Usage typically omits it.
- Invoice IDs [may be filled only after the period closes](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/invoice_detail/dataset.md), so a re-import must be able to add them.

### Tags and allocation columns

- [`Tags`](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/tags.md) is one JSON object of finalised tags. A value may be `true` or null, and keys may carry a scheme prefix.
- Split-cost rows (`AllocatedMethodId`, `AllocatedResourceId` and related columns) [sum back to the origin charge](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/attributes/data_generator_calculated_split_cost_allocation_handling.md). A null `AllocatedResourceId` with a method present means [the unallocated remainder](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/allocatedresourceid.md).
- **Inference:** this is allocation done by the provider before import. Mark it, so it is not mistaken for CostCraft's own.
- Tags and requester columns [may hold personal data](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/dataset.md). Import only the tag keys the user picks.

### What providers actually deliver

| Provider | Documented FOCUS version | Gaps that affect the ledger |
| --- | --- | --- |
| AWS | [1.0 and 1.2](https://docs.aws.amazon.com/cur/latest/userguide/what-is-data-exports.html) | [Issuer name, SKU and unit prices may be null](https://docs.aws.amazon.com/cur/latest/userguide/table-dictionary-focus-1-2-aws-conformance.html). For its native report, AWS says invoice ID is blank until final, and [later refunds or credits can still change it](https://docs.aws.amazon.com/cur/latest/userguide/view-finalized-cur.html). |
| Microsoft | [1.2-preview](https://learn.microsoft.com/en-us/azure/cost-management-billing/dataset-schema/cost-usage-details-focus) | [No invoice ID for Enterprise Agreements; list or contracted cost is 0 where unknown](https://learn.microsoft.com/en-us/cloud-computing/finops/focus/conformance-summary). |
| Google | [Preview; gaps listed up to 1.2](https://docs.cloud.google.com/billing/docs/how-to/export-data-bigquery-tables/focus-export) | No invoice ID, issuer, commitment columns, or Purchase and Credit categories. Credits are netted into billed cost and detailed in `x_Credits`. |
| Oracle | [Not stated](https://docs.oracle.com/en-us/iaas/Content/Billing/Concepts/costusagereportsoverview.htm) | Billed cost excludes tax and may differ from the invoice. Billed and effective come from the same source field. No source is mapped for list cost or billing period. |

**Inference:** the importer needs a per-provider profile, and invoice totals must be enterable by hand. Without an invoice ID, reconcile by issuer, billing account, billing period and currency.

## Aggregation: what must stay, what is lost

**Must stay in the grouping key:**

| Purpose | Columns |
| --- | --- |
| Invoice match | `InvoiceIssuerName`, `BillingAccountId`, `InvoiceId`, `InvoiceDetailId`, `BillingPeriodStart`, `BillingPeriodEnd`, `BillingCurrency` |
| Meaning of the amount | `ChargeCategory`, `ChargeClass`, `PricingCategory`, `CommitmentDiscountId`, `CommitmentDiscountStatus` |
| Time | charge period, bucketed by month for usage; purchases keep their own start and end |
| Allocation | `ServiceProviderName`, `SubAccountId`, `ServiceCategory`, `ServiceName`, the chosen tag keys |
| Only when used | `PricingCurrency` with its amount; `ConsumedUnit` or `PricingUnit` with its quantity; `RegionId`, `SkuId`; `AllocatedMethodId`, `AllocatedResourceId` |

Nulls must form their own group. Quantities may be summed only within one unit, and [unit prices must never be summed](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/specification/datasets/cost_and_usage/columns/listunitprice.md).

**Lost:** resource detail, hourly and daily shape, unit prices and tier effects, unselected tags, charge descriptions, contract drawdown detail in `ContractApplied`, and the match between a correction and its original row. "Every figure traces to its source lines" therefore ends at the aggregated line, unless the line also points to the source file and its key.

**Size check:** the 100,000-row sample falls to 992 lines with a monthly key close to the one above, about 10,100 with all tags, and about 45,200 with resource ID (own measurement). The sample is version 1.0, so it has no invoice columns. Resource ID is the column to leave out by default.

## Not confirmed

- Whether any of the four providers has announced a date for 1.4 or 1.5, or for the Invoice Detail and Billing Period datasets. The export pages read here do not mention them.
- Which FOCUS version Oracle targets. Its table still lists `ChargeSubcategory`, which was [removed in 1.0](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/v1.5/CHANGELOG.md).
- Whether AWS's statements about late invoice IDs and changes to final reports, written for its native report, hold equally for its FOCUS export.
- The real precision of current exports. The sample is anonymised 2024 data, 94% AWS, all with 11 decimals, which may be an artefact of how it was published. It contains no flagged corrections.
- Whether the aggregation ratio holds for a real client. It depends on tag and account variety.
- Trademark conditions for saying "FOCUS compatible". Only the document licence was checked.
