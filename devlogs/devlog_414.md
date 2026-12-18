# Devlog 414 — Dolibarr source-model review drafted: three EKOS defects the review exposed (RFC 0325 P3.C4)

**Date:** 2026-12-18
**PRs:** — (direct to `main`)
**Branch:** main — EKOS `a5db84c5`, `c7ec9f6d`; ekos-lakehouse `cb9390a`, `5c0d8c5`; ekos-lakehouse-dolibarr (local)

---

## Summary

Preparing the Dolibarr source-model review for a person (P3.C4) found that a third of what it asked was EKOS's
own noise, and one subject was wrong for every table. Three fixes: dbt objects are no longer identity candidates
(246 → 16 items), Dolibarr's `nameintable` maps a model field to its real column (four false "missing
columns"), and a column MySQL sets `ON UPDATE CURRENT_TIMESTAMP` makes a table `db_maintained` (0 → 264 tables).
Every remaining item was then drafted with its evidence — 303 conflicts, 139 PII candidates, 443 scope rows,
433 write behaviours, 16 identity pairs — in `ekos-lakehouse-dolibarr/review/decisions.md`, with
`review/apply.sh <name>` to record them as that person's and sign off. Nothing was recorded in the real ledger;
the script was rehearsed on a copy of the workspace.

---

## The defects

| Where | Defect | Fix |
|---|---|---|
| `identity` `DefaultResolver` | compiling the generated pipeline put its dbt silver models and `sources.yml` declarations among identity candidates: 245 of 246 items (`dolibarr__llx_facture = dolibarr__llx_facturedet`, `llx_commande` (dbt source) = `llx_commande` (script)) | an object with `dbt_kind` is never a candidate; `SCORING_VERSION` 4, pass `v4-identity4` (`a5db84c5`) |
| `recovery` `php_analyzer` | a Dolibarr `$fields` entry's `nameintable` names the column it is stored in; the model keyed columns by the field, so `llx_adherent.typeid/civility_id/country_id/status` were "missing" | the column is `nameintable` when given, the field kept as `field`; `php-analyzer/4` (`a5db84c5`) |
| `semantic` `write_behaviour` | the update class looked only for iDempiere's `updated` column: all 433 Dolibarr tables `no_updated_column` | a live column with `on_update` (MySQL / MariaDB `ON UPDATE CURRENT_TIMESTAMP`) is `db_maintained`, cited by name (`c7ec9f6d`) |

## How the drafts were decided

- **Conflicts (303).** 198 were a migration script's historic `CREATE TABLE` against the 24.0.4 install script;
  each was checked against the live catalog: 165 agree with the install script (pick it), 33 do not — the demo
  database was upgraded from older releases and still differs (`batch varchar(30)`, `llx_societe_perentity`
  lacks five columns): "both valid", with the difference in the note. 101 "required in PHP, nullable in the
  database": NULLs were **counted** (aggregates only) — 23 columns hold NULLs despite the rule
  (`llx_facture.subtype` 399 of 400), 70 hold none, 8 tables are empty; the database's claim is picked with the
  count in the note. 12 model-vs-database misses: the database, with the reason (a ModuleBuilder template, a
  module not installed, fields 24.0.4's tables lack).
- **PII (139):** 91 confirmed (emails and IBANs hashed, the rest redacted), 48 rejected by stated reasons
  (message ids, counters, template placeholders, chart-of-accounts numbers, the company's own sites and bank
  accounts).
- **Scope:** EKOS's proposal, except four "log" tables that are business history (leave balances, order status,
  price history) kept in.
- **Identity:** all 16 rejected — each pair is two tables in the database.

## Knowledge Captured

- **A review is only as good as what EKOS feeds it.** Compiling the lakehouse's generated pipeline into the
  source project's ledger leaks into every name-based step: name resolution (devlog_413), identity (here). The
  rule both times: a dbt object is a reference or a file-keyed artifact, never a second definition.
- **Measure before deciding a nullability conflict.** The model's `notnull` is a form rule; the REST API path
  leaves `subtype` NULL on 399 of 400 invoices. A count turned 23 conflicts from "pick one" into findings.
- **Each `conflicts resolve` reopens the ledger (~10 s).** 303 decisions take ~50 min; a bulk path would help.
- **`gh` lost its login mid-session**; SonarCloud and the GitHub Actions run list are readable without it.

---

## Files Changed

| Repository / file | Change |
|---|---|
| EKOS `crates/identity/src/lib.rs`, `crates/semantic/src/lib.rs` | dbt objects excluded; scoring v4 |
| EKOS `crates/recovery/src/php_analyzer.rs` | `nameintable` |
| EKOS `crates/semantic/src/write_behaviour.rs` | `db_maintained` |
| ekos-lakehouse `Cargo.lock` | EKOS pins |
| ekos-lakehouse-dolibarr `review/decisions.md`, `review/apply.sh` | the drafted review |
