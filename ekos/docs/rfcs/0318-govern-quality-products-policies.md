# RFC 0318: ekos-govern — quality rules and scores, data products, access policies and requests, estate health

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299, Phase 6 ("RFC 0289" in the plan of 2026-12-21). Plan subtasks P6.8, P6.9, P6.14, P6.15,
P6.17, P6.18, P6.19 (DCAT, data contracts).
**With:** RFC 0315 (assets, domains; G4, G5, G8, G12), RFC 0316 (labels, critical data elements), RFC 0317 (lineage).

**Builds on:**
- RFC 0156 (validation tiers with a planted control);
- RFC 0180/0181 (console roles, read scopes);
- RFC 0193 (masks), RFC 0196 (health, run facts), RFC 0215/0228 (mart specifications), RFC 0258 (dashboards);
- RFC 0296 (the DQ register in lakehouse-docs);
- RFC 0308–0311 (the SQL endpoint), RFC 0312 (ekos-flow).

## 1. Problem

Quality exists as rules without a score. On iDempiere:

- 15,873 generated dbt tests;
- a register of 16,272 `DQ-nnn` rules in lakehouse-docs;
- reconciliation with a planted control on every run.

Nothing adds these up per asset, product or domain. A steward cannot add a rule without writing a dbt model.

Products exist as approved marts: Dolibarr has 3 `LakehouseMart` and 6 `LakehouseApproval` facts. Nothing describes
a product for the people who will use it.

Access is controlled on metadata (read scopes) and by schema per role at the SQL endpoint. There are no row filters,
no column masks, no requests, and no audit of access decisions.

## 2. Rules

`GovernRule` is keyed by its asset and its name. It holds:

- the asset (column, table, measure, product);
- the dimension: completeness, uniqueness, validity, consistency, accuracy, freshness or reconciliation;
- the check (§2.1);
- a severity, a threshold, and an owner;
- a state: `proposed` or `active`.

### 2.1 Checks, closed set

| Check | Means | Compiled to |
| --- | --- | --- |
| `not_null`, `unique`, `accepted_values` (a list), `relationships` | dbt's | generated dbt tests (silver, gold) |
| `pattern` | a regular expression the engine supports | a generated singular test |
| `range` | a minimum or maximum, or "never negative" | a generated singular test |
| `freshness` | maximum age of the newest row | the lakehouse's freshness check (RFC 0196) |
| `reconciliation` | a measure equal to its source total | the existing reconciliation; the planted control is part of it |
| `sql` | a query returning the failing rows' count | run through the guarded executor (read-only, single SELECT, RFC 0242); never a statement that writes |

### 2.2 Life cycle

1. **Existing tests are rules already.** Every generated test and reconciliation becomes an active rule, from the
   same derivation lakehouse-docs uses for `DQ-nnn` (G11). Their ids keep the register's numbers.
2. **A steward adds a rule** in the console's form or as YAML in the project (`govern/rules/*.yaml`). It is saved as
   `proposed`, compiled into the pipeline's tests by `lakehouse generate`, and becomes `active` when its owner
   approves it.
3. **Results are facts.** Each run's result per rule is recorded: pass or fail, failing count, time and run id. It is
   never a sample row.

## 3. Scores

A score is **computed from rule results, never asserted**.

**Per asset:** the share of active rules that passed on the last run, weighted by severity (critical 4, high 3,
medium 2, low 1).

**Two gates override the number:**
- A failed reconciliation, or a planted control that did not fire, makes the asset **unverified**. The number is
  then not shown as a grade.
- An asset with no active rule has **no score**, and estate health counts it.

**Roll-up:** column → table → product → domain, by severity-weighted share over all contributing rules. The page
lists the worst contributing checks, each with its last run and evidence.

**Thresholds:** set per domain, stricter for critical data elements (RFC 0316 §3). Each asset is in a band (good,
warning, failing) against its threshold.

**Trend:** the score per run over time, from the result facts.

## 4. Data products

`GovernProduct` is keyed by its name. It holds:

- purpose, owner and domain;
- its marts, dashboards and tables;
- its terms;
- service levels: freshness and availability, from the plan's schedule;
- how to request access;
- a state: `draft` or `published`.

It is drafted from an approved mart specification (RFC 0215/0228): purpose from the specification, measures and
terms from its resolution, freshness from the schedule. It is published by its owner, which is human-only.

**The product page** shows:
- what it is, with its terms and their definitions;
- its contents;
- its quality (§3);
- its lineage summary;
- its approvals: the mart's approval bound to the specification's digest, and the product's publication;
- how to get access.

**Exports**, each byte-identical for a ledger commit:
- **DCAT:** `dcat:Dataset` per table or mart and `dcat:DataService` for the SQL endpoint, through the RDF writer of
  RFC 0270.
- **Open Data Contract Standard YAML** per product: schema from the compiled columns, quality from active rules,
  service levels, owners. Imported contracts arrive as proposed rules.

## 5. Policies

`GovernPolicy` is keyed by its name, in a small YAML schema of our own (G4):

```yaml
policy: finance-analysts-read-sales
on: { product: sales }              # or: asset, label, domain
grant: [read]
to: { group: finance-analysts }     # an OIDC group or a console role (G5)
row_filter: "org_id IN (11, 12)"    # optional: a predicate over the table's columns
mask:                               # optional: per label or column
  personal-data: hash               # null | hash | partial | none
min_group_size: 10                  # aggregates over labelled rows below this size are refused
expires: 2027-06-30                 # optional
```

- **Deny by default.** Without a policy that grants, a label's columns are masked and a product's tables are not
  visible.
- **Approval:** authored by the asset's owner, approved by a second person, then compiled. Publishing is
  human-only.
- **Audit:** every change is a fact.

### 5.1 Enforcement points

| Point | How | State today |
| --- | --- | --- |
| The SQL endpoint (`lake-endpoint`, Phase 4) | Roles from the policies. Row filters and masks are applied by a logical-plan rewrite before optimisation: a labelled column is replaced by its mask expression at the scan, so no join, aggregate or `CASE` reaches the clear value. Aggregates over labelled rows below `min_group_size` are refused | Users with SCRAM passwords and roles that see a set of schemas. **No row filter and no mask: new engine work** |
| Superset | Row-level-security rules and dataset permissions synchronised through its API (P6.18) | Not synchronised |
| The ledger and MCP | Read scopes (RFC 0181), unchanged | Exists |
| Gold publication | A mart with a labelled column is not published into a product whose audience may not read that label | New check in `lakehouse gold publish` |

Every access decision at the endpoint is an audit fact. It records who, what, the policy that decided, and the time.
It never records a query result.

**EKOS manages no database account on a source system.**

## 6. Access requests

`GovernRequest` holds the requester (an identity), the product or asset, a purpose, a duration and a state:
`requested`, `approved`, `refused` or `expired`.

- Raised in the console or by API token.
- Decided by the owner: human-only.
- An approval creates a time-bound policy grant that expires on its own.

Every step is an audit fact. The requester, owner and purpose are work identities and text the person typed. No
contact details are stored beyond the console's (RFC 0315 §4).

## 7. Estate health

Per domain:

- coverage: described columns, owned assets, approved terms, labelled personal data confirmed;
- assets without an owner, without a description, without rules;
- terms in draft;
- failing and unverified assets;
- open questions and conflicts (RFC 0254, RFC 0172);
- stale sign-offs.

**Each count links to its list.** The list is a ledger query, so scenario 3's "a count that matches a ledger query"
holds by construction. Each item has its action: assign an owner, approve a term, confirm a label, fix a rule.

## 8. What must hold (tests)

- **Scores are computed:** a planted failing row fails its rule; the score, the band and the product state change;
  an alert fires (scenario 4).
- **Denied means denied:** for every policy shape (grant, row filter, each mask kind, `min_group_size`, expiry), a
  query that should be denied is denied at the endpoint and in Superset.
- **No clear value through any path:** a masked column never returns a clear value through any query shape. The
  shapes are generated: joins, subqueries, `CASE`, casts, string functions, `UNION`, window functions, and aggregates
  grouped below the minimum.
- **Unverified is unverified:** with the planted control removed, the asset reads unverified whatever its pass rate.
- **No values stored:** rule results hold counts, never rows.
- **Byte-identical exports:** DCAT and the data contracts.
- **Human-only:** approving a rule, publishing a product or policy, and deciding a request are refused through MCP
  and API tokens.

## 9. Release (G8)

1. **Step one:** rules, scores, products, health, DCAT and data contracts.
2. **Step two:** policies, enforcement and requests. They are released only when the query-shape tests pass at the
   endpoint and in Superset.

## 10. Log

### 10.1 P6.17 and P6.18, first slice, 2026-12-24 (EKOS 33530560, f99721bd; ekos-lakehouse c6fccf4; ekos-superset 8f24f36)

- **The compiler** (`ekos_govern::compile`, `ekos govern policy compile`) reads approved, unexpired policies with the
  catalog's labels:
  - each grant goes to a group, over the tables its target reaches (product, asset, label, domain);
  - drafts, changed, expired and withdrawn policies, and grants to a person, are listed as not compiled;
  - `resolve` is the one rule every enforcement point applies. Rows: those any grant admits (`(f1) OR (f2)`).
    Columns: a labelled column is `null` unless a grant names it, or one of its labels, with a kinder mask (§5:
    deny by default).
- **The SQL endpoint** (ekos-lakehouse `lake-endpoint`, `[endpoint] policies`; the file from
  `lakehouse policies compile`, tables named as the lake serves them):
  - a role's table with a rule is served through a guarded table, whose scan filters the rows and puts each masked
    column's expression in its place before anything above sees it (§5.1's plan rewrite at the scan);
  - `hash` is SHA-256 in hex and `partial` the first two characters plus `***`; a missing value stays missing.
- **Superset** (§5.1, P6.18):
  - it reads the endpoint as the person's role, through ekos-superset's `endpoint_user` (`DB_CONNECTION_MUTATOR`);
  - `lakehouse dashboards access` keeps `ekos:<group>` roles: endpoint connection access and the datasets the
    grants reach. A hand change is drift, put back. Row-level security is not mirrored into Superset, because the
    endpoint applies it for every client.
- **The query-shape tests (§9 step two)** pass at the endpoint (a filter on the clear value matches nothing; an
  aggregate sees only the mask) and through Superset (a scratch copy of the native Dolibarr estate: the same column
  hashed for an analyst and clear for a steward, a row filter giving 161 of 277 rows). RFC 0320 §9.3 has the run.
- **Not yet:** `min_group_size`; an audit fact per access decision (the endpoint logs the role and the policies
  that applied); the gold publication check; a product's tables invisible without a grant (schemas still decide
  visibility); expiry notifications.
