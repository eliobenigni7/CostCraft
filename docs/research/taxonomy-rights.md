# What may CostCraft ship and say about TBM taxonomies?

Research for issue #4. Sources read on 27 December 2026. This is fact-finding, not legal advice. Points marked *Inference* are our reading, not something a source says.

## Answer

- **Do not ship the TBM Council taxonomy.** This covers its lists, definitions, codes, diagrams and close paraphrases. The Council reserves all rights, its site terms bar modification, redistribution and commercial use, and no open licence was found.
- **A copy in a government document does not free it.** The US budget guidance that reprints version 3.0 marks that material as the Council's copyright.
- **What stays open.** CostCraft can ship its own classification, written from scratch, plus an import that lets users load a taxonomy they are entitled to use. *Inference:* the user's rights then depend on their own terms with the Council.
- **Best open bases.** FinOps FOCUS (CC BY 4.0) fits cloud services. The IT section of the US federal Product and Service Codes (PSC) fits towers, with a caveat about its origin. Neither covers cost pools, so CostCraft should write those itself.
- **Permission route.** No licensing programme was found. The terms allow exceptions the Council grants and give a contact address. A written request is the only visible route.

## Terms that apply to the taxonomy

**Site terms.** The [terms of use](https://community.tbmcouncil.org/browse/termsofuse) name Apptio and the TBM Council together as owners or licensors. They allow internal, non-commercial use with notices kept. They forbid modification, distribution, use on another website or networked environment, and use that competes with the two entities. The [taxonomy page](https://www.tbmcouncil.org/taxonomy/) reserves all rights and links to those same terms.

**Member terms.** The separate [terms and conditions](https://community.tbmcouncil.org/termsandconditions) say they grant no rights in Council intellectual property. They also bar using shared information to market or sell a derived product. A CostCraft contributor who is a Council member should note this.

**Notices in the documents.**

| Version | Notice | Source |
| --- | --- | --- |
| 1.0 (file dated 2013, notices dated 2014 and 2015) | Technology Business Management Council, all rights reserved, on nearly every page | [Council PDF](https://www.tbmcouncil.org/wp-content/uploads/TBM-Taxonomy-v1.0November2013.pdf) |
| 3.0 (2018) | Copyright credited to the TBM Council beside the reprinted material | [OMB FY22 guidance](https://trumpwhitehouse.archives.gov/wp-content/uploads/2020/11/FY22ITBudget_CapitalPlanningGuidance.pdf), PDF pages 17, 18, 54, 55 and 57 |
| 4.0 | Not read | [Council library](https://community.tbmcouncil.org/viewdocument/tbm-taxonomy-v40-final-documents) |
| 5.0.1 (2025) | Not read. The [library page](https://community.tbmcouncil.org/viewdocument/the-tbm-taxonomy-50-ungated) asks visitors to accept copyright terms before download, which we did not do | Same page |

**Permission.** The site terms give info@tbmcouncil.org and a postal address. The [Standards Committee page](https://www.tbmcouncil.org/standards-committee) says the committee governs the taxonomy but describes no permission process.

**Other vendors.** The Council's own [provider list](https://www.tbmcouncil.org/?p=26793) names commercial products from several companies and states no licence requirement. That shows tolerance of a TBM software market. It does not show on what terms those vendors use the taxonomy.

## Government reuse

US law gives no copyright to works of the federal government, but the government can hold copyrights transferred to it ([17 USC 105](https://www.law.cornell.edu/uscode/text/17/105)). [USA.gov](https://www.usa.gov/government-copyright) adds two limits: government documents may contain third-party material, and US works may still be protected abroad.

The OMB guidance above is a clear case of the first limit. Its cost pool, tower and definition sections carry the Council's copyright line. They are not a public-domain source.

Washington State's [taxonomy standard](https://watech.wa.gov/sites/default/files/2023-09/Std_113.30_adopted_1-12-23.pdf) tells agencies to follow the Council's published version. It grants the public no licence.

## What copyright may leave open

The US Copyright Office says ideas, methods, systems, names and short phrases are not protected ([Circular 33](https://www.copyright.gov/circs/circ33.pdf)).

*Inference:* the general method (cost sources flow to technology resources, then to services, then to consumers) and ordinary single labels such as "hardware" are low risk. Copying the full selection, order, hierarchy or definitions is not. EU and Italian law, including database rights, were not researched.

## What CostCraft may say

*Inference, based on the terms found:*

- Describing the discipline as "technology business management" is common. [IBM's own explainer](https://www.ibm.com/think/topics/technology-business-management) uses it as a plain name, without a trademark sign.
- A factual sentence such as "can import a taxonomy you supply" is safer than "TBM Council compatible", "certified" or "standard".
- Do not use the Council's logo or imply endorsement. Keep the non-affiliation line already in the README.
- The site terms allow links only to the Council's home page without permission. The project should decide whether to follow that in its public docs.

## Open alternatives

| Source | Licence | Cost pools | Towers | Solutions | Notes |
| --- | --- | --- | --- | --- | --- |
| [FinOps FOCUS 1.4](https://focus.finops.org/docs/specification/v1-4/columns/cost-and-usage/service-category/) | [CC BY 4.0](https://github.com/FinOps-Open-Cost-and-Usage-Spec/FOCUS_Spec/blob/working_draft/license.md) | None | Good for cloud | Partial | 19 service categories, with subcategories. No labour, facilities or telecom |
| [US PSC manual](https://acquisition.gov/sites/default/files/manual/PSC%20Manual%20April%202024.pdf), IT section | Prepared by GSA. No copyright or licence notice found, so public-domain status in the US is inferred | Weak: separates labour, as-a-service and products | Strong: 10 IT areas | Weak | See caveat below |
| UN CPC ([2.1 text](https://unstats.un.org/unsd/classifications/unsdclassifications/cpcv21.pdf)) | UN copyright, all rights reserved | Weak | Weak | Weak | Product statistics, not internal IT |
| UN ISIC, COFOG ([UNSD](https://unstats.un.org/unsd/classifications/)) | Not confirmed | None | None | None | Classify industries and government functions. Possible tags for business units |
| [UNSPSC](https://unspsc.org/faqs) | Not confirmed. See "Not confirmed" | Weak | Partial | Weak | Purchasing codes. Useful for vendor spend mapping |
| EU [CPV](https://op.europa.eu/en/web/eu-vocabularies/dataset/-/resource?uri=http://publications.europa.eu/resource/dataset/cpv) | Reuse terms for EU Vocabularies are [available on request](https://op.europa.eu/en/web/about-us/legal-notices/publications-office-of-the-european-union-copyright) | Weak | Partial | Weak | Public procurement codes |

Fit ratings are our judgement (*inference*).

**PSC caveat.** The manual (PDF page 16) says its IT structure is "modeled after industry best practices", and names the TBM Framework among them. Its ten areas closely follow the federal IT towers. The document is federal, but the structure may owe something to the Council's work. It is a useful cross-check and a poor thing to copy whole.

**FOCUS in an MIT or Apache repository.** *Inference:* keep any FOCUS values in a separate data file with its own CC BY 4.0 notice, credit and a note of changes. Do not present them as MIT or Apache content.

## Suggested position for the design

1. Ship a small original starter classification with CostCraft's own names, definitions and codes. Record how it was written, without the Council's text at hand.
2. Include FOCUS service categories as a separate, credited data file.
3. Treat every classification as user data: versioned, replaceable and importable.
4. Keep Council content out of the repository, samples, tests, screenshots and prompts for agents.
5. If bundling the Council's taxonomy ever matters, ask for written permission that covers modification, redistribution and commercial use by downstream users. Anything narrower would not suit an MIT or Apache project.

## Not confirmed

- The notices inside taxonomy versions 4.0 and 5.0.1, and the copyright terms shown before download.
- Whether listed vendors hold a licence, or whether the Council has granted one to anyone.
- A search summary says a CIO.gov white paper describes the TBM framework as open source. The paper could not be opened, and no licence supporting that description was found.
- UNSPSC terms. Search excerpts of its FAQ say the codes are free to embed but mention an addendum. The site refused access, so neither point was verified.
- Current UN reuse terms, and whether ISIC and COFOG carry the same notice as CPC.
- Any explicit public-domain statement by GSA for the PSC manual, and its status outside the US.
