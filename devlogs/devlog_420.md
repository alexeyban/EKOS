# Devlog 420 — ekos-govern P6.7 (first slice): sensitivity labels that follow the data; two PII name-rule bugs fixed (RFC 0316 §4, RFC 0157)

**Date:** 2026-12-22
**PRs:** — (pushed to main)
**Branch:** main

---

## Summary

Every column the PII review proposes now carries a label from a taxonomy, and labels follow the data:

- **Applied before anyone confirms:** the RFC 0157 rule; only a person confirms a label or takes it off, with a
  reason.
- **Propagated** from the source table to its script declaration, bronze copy, silver model and on to gold through
  dbt's `column_lineage`.
- **Stopped only with a recorded reason:** a mask chosen in the review, or a person's downgrade.

A property test over 300 random lineage graphs checks that no label disappears downstream without a reason. It fails
when propagation is cut after the first step.

Running the label view on the fixture exposed two bugs in EKOS's shared PII name rules (RFC 0157), also used by
profiling and the review: `c_email_address` was a postal address, and `ss_net_profit` a national id. Both are
fixed.

| Estate | Labelled columns | Where | Gold |
| --- | --- | --- | --- |
| Dolibarr | 567 | own on 291 source and script columns, propagated to bronze and silver (140 each) | none, rightly: the marts' pass-through columns are company names, and their measures are aggregates |
| iDempiere (`--project idempiere`) | 236 | own only: 178 live, 58 script | none: this project holds iDempiere's code and database, not its lakehouse pipeline |

iDempiere's labels by class: 76 postal address, 57 credential, 52 e-mail, 24 payment card, 10 phone, 9 bank account,
4 national id, 2 IP address, 1 date of birth, 1 person name. The label view took 303 s cold (debug build, the review
state recomputed after its cache version moved).

---

## P6.7 — labels

### What was built

| Part | Does |
| --- | --- |
| `crates/govern/src/labels.rs` | `TAXONOMY` (personal: e-mail, phone, postal address, person name, date of birth, national id, IP address, unspecified; financial: payment card, bank account; credentials; each `confidential` or `restricted`, the RFC 0296 levels), `Evidence` (the PII review item with the person's decision), `Decision` ↔ `GovernLabel` (a person's confirm or downgrade, keyed by column and label), `bronze_edges`, `lineage_edges`, `compute`, `propagate`, `of_asset` |
| Page facet `labels` | a column's own labels, or every labelled column of a table; "labels" left `not_yet` |
| `ekos-read::govern::labels` | per label own and propagated counts, every placement with state, origin and path, exceptions, review classes with no label |
| `ekos govern label list\|taxonomy` (read), `confirm\|downgrade` (review, human-only) | a downgrade needs `--reason`; the column must carry the label |
| Cache | the index carries the column edges and the label decisions. The CLI brings the review state up to date first (`review::review_state`), since evidence comes from its PII items |

### How a label moves

1. **Evidence:** a PII review item names a source table and column by bare name. The label lands on that table's
   source (live) and script assets: one table, two declarations. The live table comes first, so a path shown to a
   reader starts at the source system.
2. **State:**
   - with no decision, `applied`;
   - a review `confirm`, `confirmed`;
   - a review `reject`, `downgraded` at the source, so the label goes no further;
   - a person's `GovernLabel` decision overrides both.
3. **Propagation** follows:
   - **source/script → bronze:** same bare name, same column (bronze loads the source as it is);
   - **bronze → silver → gold:** dbt `column_lineage` (`column → [upstream table, upstream column]`), with a
     model's name taking precedence over a source's.
4. **Exceptions:**
   - a mask chosen in the review (`confirm` with `mask: hash|redact`) is applied where silver is built (RFC 0193).
     There the label stays on the column with the exception "masked (hash) as decided in the PII review", and goes
     no further;
   - a person's downgrade anywhere stops it the same way, with their reason.
5. **Aggregates:** a dbt measure is not in `column_lineage`, so a sum over people never inherits a person's label.
   RFC 0316 §4.3's aggregate exception therefore holds by construction for dbt models. It is not yet enforced as a
   rule (`min_group_size`, RFC 0318 §5).

### PII name rules (RFC 0157): two bugs, fixed

| Column | Before | After | Why |
| --- | --- | --- | --- |
| `c_email_address`, `EMAILADDRESS` | postal address | e-mail | `address` was checked before `email` |
| `client_ip_address` | postal address | IP address | the same, for `ip_addr` |
| `ss_net_profit` | national id | none | names are also compared run together (`ssnetprofit`), so the short fragment `ssn` matched across words |

- **The rule now:** a fragment of three letters or fewer must be a whole word. A multi-word fragment still matches
  run-together names (`CREDITCARDNUMBER`), and a single word anywhere (`CustomerEmail`).
- **The effect:** the review's cache version moved (`CACHE_VERSION` 5), so every project recomputes its PII items.
  A sign-off over a column whose class changed goes stale, as it should. `REVIEW_VERSION` stays, so other subjects'
  sign-offs hold.
- **Direction of the change:** both fixes reduce over-marking, and neither lets a real e-mail or identity number
  through unmarked: `email_address` is still personal, now with the right class.

### Decisions

- **Labels read the review; they do not replace it yet.** RFC 0316 §5 makes the `pii` subject the `labels`
  subject. For now a review decision counts as the person's decision, and `ekos govern label` adds decisions the
  review has no form for, such as a downgrade downstream.
- **A column is a node (`<table>.<column>`) even without a column asset.** Bronze tables list no columns of their
  own, yet carry the source's.
- **The taxonomy is the PII classes, and a test holds them equal.** The first Dolibarr run found an `ip_address`
  item with no label. An unknown class must never silently drop a label.

### Not in this slice

- **Data-pattern and code evidence.** Profiles (RFC 0252) have never been run on either estate. Scenario 7 ("a new
  e-mail column is proposed and masked before anyone confirms") works today by name only.
- **A project taxonomy file** (`govern/labels.toml`).
- **The review subject rename** (`pii` → `labels`).
- **Masks applied downstream on the lakehouse** for a label proposed but not yet decided. Today a mask is applied
  only once a person chooses it in the review (RFC 0193).

---

## Knowledge Captured

- `column_lineage` on dbt `Table` objects is `column → [upstream table or model name, upstream column]`. Only
  pass-through columns are listed: an aggregate measure is not.
- A PII review decision is `{"pii": "confirm", "mask": "hash"|"redact"}` or `{"pii": "reject"}`.
- The label view on Dolibarr took 101 s in a debug build, most of it recomputing the review state after the cache
  version moved.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/crates/govern/src/labels.rs`, `facets.rs`, `lib.rs`, `Cargo.toml` | labels; page facet |
| `ekos/crates/govern/tests/labels.rs`, `assets.rs` | tests, including the random-graph property test |
| `ekos/crates/read/src/govern.rs` | edges and decisions in the cache; evidence from the review; `labels` |
| `ekos/crates/cli/src/commands/govern.rs`, `app.rs`, `catalogue.rs`, `review_guard.rs`, `review.rs` | `ekos govern label …`; review cache version 5 |
| `ekos/crates/common/src/pii.rs` | rule order; whole-word short fragments; tests |
| `ekos/crates/cli/tests/govern_e2e.rs` | the label lifecycle |
| `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md`, `TODO.md` | labels |
