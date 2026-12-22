# ekos-govern P6.2: Microsoft Purview's retirement and how content leaves it

Input to RFC 0315–0318 (import from Purview, decision G2). Read from Microsoft's own pages on 22 Dec 2026. No account
was used: creating one is not possible (below), and the part of the spike that needs a real account is still open.

## The retirement

- **Microsoft's announcement:** a Tech Community post by darrenportillo, published 11–12 Nov 2026. Its short link is
  <https://aka.ms/DG-Deprecation>, which leads to
  <https://techcommunity.microsoft.com/blog/microsoft-security-blog/a-next-step-in-the-evolution-of-the-microsoft-data-governance-strategy/4572227>.
  It says: "Microsoft Fabric is now our data governance solution, and Purview Data Governance will be retired a year
  from now… Support for Purview Data Governance will end Nov. 12, 2027." It also says: "The OneLake catalog is now the
  single foundation for governing data across your entire estate."
- **Banner on every Purview data governance page:** for example <https://learn.microsoft.com/purview/unified-catalog>,
  checked word for word. It reads: "Microsoft Purview Unified Catalog and classic Microsoft Purview data governance
  capabilities (formerly Azure Purview) are being retired. Microsoft Purview as a whole is not being retired… New
  Microsoft Purview data governance accounts can no longer be created, and existing data governance capabilities will
  remain in maintenance mode through November 12, 2027."
- **What stays:** Purview's data security and compliance (classification, labelling, data-loss prevention).
- **What is not published:**
  - the "detailed transition guidance" the post promises: the post links to none;
  - a migration tool;
  - a removal or deletion date after 12 Nov 2027;
  - any statement that the APIs keep working during maintenance.

  A reader asked in the comments whether glossaries, data products, critical data elements and data quality will come
  to Fabric. The question was unanswered.
- **The plan's claim holds, with two corrections:**
  - "Maintenance mode" is the banner's word; the announcement says support ends on 12 Nov 2027.
  - The source is a blog post plus the banners, not a separate retirement document.

## Ways out, per kind of content

Every path below authenticates the same way: a Microsoft Entra service principal, client credentials for
`https://purview.azure.net`, and a data-plane role (Data Reader for the Data Map, Data Catalog Reader for the Unified
Catalog; <https://learn.microsoft.com/purview/data-gov-api-rest-data-plane>). **No page says whether any of them keeps
working during the maintenance period.**

| Content | Path | API version | Source |
| --- | --- | --- | --- |
| Classic glossary: terms, hierarchy, status, experts and stewards | Data Map API (Atlas v2): `https://{account}.purview.azure.com/datamap/api/atlas/v2/glossary…`, `/glossary/{id}/terms` | `2023-09-01` (GA); previews `2023-10-01-preview`, `2024-03-01-preview` | <https://learn.microsoft.com/rest/api/purview/azure.analytics.purview.datamap/versions>. After migration to the Unified Catalog, "Classic term APIs become read-only" (<https://learn.microsoft.com/purview/unified-catalog-glossary-terms-migrate>) |
| Classic glossary as a file | Portal: Export terms to CSV; the columns follow the term template | — | <https://learn.microsoft.com/purview/legacy/how-to-import-export-glossary> |
| Unified Catalog: glossary terms, governance domains, data products, critical data elements, OKRs, access policies, data assets | Unified Catalog API: `https://{account}.purview.azure.com/datagovernance/catalog/…` (`terms`, `businessdomains`, `dataProducts`, `criticalDataElements`, `dataAssets`) | `2025-09-15-preview`, `2026-03-20-preview` (public preview only; covers only the GA features) | <https://learn.microsoft.com/rest/api/purview/unified-catalog-api-overview> |
| Asset descriptions, contacts, classifications on columns | Data Map API, Entity (`/datamap/api/atlas/v2/entity…`) | `2023-09-01` | Versions page above. **Not confirmed** that classifications and contacts come back in the entity payload |
| Lineage | Data Map API: `GET …/datamap/api/atlas/v2/lineage/{guid}?direction=BOTH` | `2023-09-01` | <https://learn.microsoft.com/purview/data-gov-api-create-lineage-relationships> |
| Sensitivity labels on assets | Stored "only as metadata" in the Data Map. **No API field is documented** | — | <https://learn.microsoft.com/purview/data-map-sensitivity-labels-faq> |
| Data quality rules, scores, runs | Data Quality API (public preview since Dec 2025). **Endpoint pattern not confirmed** | `2026-01-12-preview` | <https://learn.microsoft.com/rest/api/purview/unified-catalog-data-quality> |
| Everything governed, in bulk | Self-serve analytics: a 3NF model published as Delta Parquet into a Fabric lakehouse or ADLS Gen2 (preview). It holds only "governed assets", those in a data product; no deletion flags; **no sensitivity-label table** | preview | <https://learn.microsoft.com/purview/unified-catalog-self-serve-analytics> |

No CSV or JSON **export** is documented for Unified Catalog terms, domains or products. Only a bulk **import** CSV
exists for terms: `name, description, owners, experts, acronyms, resources`, then custom attributes, up to 1,000 rows.

## A test account

Every banner says new data governance accounts can no longer be created. The free-version and quickstart pages
(<https://learn.microsoft.com/purview/data-governance-free-version>) still describe creating one and carry no banner.
We have not tried. The owner has no existing account (2026-12-22). **The import is therefore built and tested on fixtures written from Microsoft's documented schemas**, and is described that way until a customer's export is available.

## What this means for the import (G2)

- **Two readers cover most content:** the Data Map API (`2023-09-01`, GA) for the classic glossary, entities,
  classifications and lineage, and the Unified Catalog API (preview) for domains, products, critical data elements
  and policies. A classic glossary CSV is the fallback for a team that exported files before access ended.
- **Sensitivity labels and data-quality results have no confirmed way out.** The import must say so.
- **Imported items stay proposals** (the plan's rule): matched to EKOS assets by qualified name, with the unmatched
  listed.
- **Still open:** confirming the API paths against a real account. That needs an existing Purview account (ours or a
  customer's) or files exported from one.
