# Devlog 412 — Dolibarr end to end: PHP + MySQL compiled, CDC-fed lakehouse, three reconciled marts (RFC 0325)

**Date:** 2026-12-18
**PRs:** — (direct to `main` in four repositories)
**Branch:** main — EKOS `32e78202`, `c9245769`, this commit; ekos-lakehouse `71cc209`…`ef0b52b`; ekos-cdc
`cd03dca`; ekos-lakehouse-dolibarr (new, local)

---

## Summary

The Dolibarr reference estate runs from source to gold. Dolibarr 24.0.4 on MySQL 8.4, with its own demo company
and generated business activity through its REST API, compiles to one ledger (PHP code, scripts, live catalog);
ekos-cdc feeds bronze (431 of 440 tables streamed, 440 of 440 reconciled green at the exact binlog position);
silver builds 440 models; three marts were described, resolved, built on DuckDB and reconciled with silver; and
a custom field added in Dolibarr flowed through as a classified schema change. The run found six defects across
EKOS, ekos-lakehouse and ekos-cdc, all fixed and pushed. Open: a person's review and sign-off, Superset, the
trace view, snapshot and restore, the video.

---

## RFC 0325 — what was built

| Component | What it does |
|---|---|
| `stack/compose.yaml`, `scripts/up.sh` | Dolibarr + MySQL with binlog prerequisites, demo company, API key, roles, network |
| `scripts/activity.py` | deterministic business activity through Dolibarr's API (49 calls a round) |
| `stack/dagster.override.yaml` | the project's variables and 6 GB for ekos-lakehouse's Dagster |
| `pipeline/marts/*.md` | three marts as descriptions |
| `docs/estate/`, `docs/results/` | 552 generated pages; every measured log |

## Implementation details worth remembering

- **Dolibarr's demo dump carries instance-bound secrets.** Its unalterable-log key (`BLOCKEDLOG_HMAC_KEY`) is
  encrypted with the demo's `instance_unique_id`; every invoice validation then fails inside a trigger with an
  empty message. The log says `dolDecrypt failed`. The module is off in the estate.
- **Dolibarr's API login is disabled by default**; an API key must be stored encrypted by Dolibarr's own
  `dolEncrypt` (`scripts/set-api-key.php` runs inside the container).
- **Invoice validation moves stock** (`STOCK_CALCULATE_ON_BILL`): the API needs `idwarehouse`. A cheque payment
  needs `chqemetteur`.
- **Dolibarr keeps money in `DOUBLE(24,8)`**: reconciliation compares their rows and keys, not values, and a
  mart's sum needed a tolerance.
- **No foreign key from an invoice line to a product**: the gold draft asked instead of joining.
- **The application changes its own schema**: an extrafield is an `ALTER TABLE … _extrafields ADD …` from PHP at
  run time, with `utf8mb3`.

## Decisions

- **Approvals in an unattended run are recorded under an identity that says so**
  (`claude-agent (unattended run; not reviewed by a person)`). Three were first recorded under the operator's
  login by mistake; the append-only ledger keeps them, and the results say so.

---

## Knowledge Captured

- **A new observer needs `PIPELINE_LOGIC_VERSION` bumped**, or every workspace built before keeps its cached
  build: Dolibarr compiled with no PHP until v12. The rule was in CLAUDE.md and still missed.
- **The interaction map was Java-only** (`JavaMethod` components): a new code language must be added to
  `interaction::declared` and to the CLI's `method_paths`.
- **ekos-lakehouse pins EKOS by lockfile**: a lakehouse binary built before an EKOS feature lacks it
  (`cargo update -p ekos`; the Mago crates stay at 1.51 by rust-version).
- **Polaris's OAuth2 tokens last an hour**: any long-running client must sign in again (ekos-cdc's sink now does).
- **Dagster's 1 GB** (stack default) cannot hold `lakehouse sync` over a 440-table ledger (exit 137).
- **`lakehouse gold publish` runs dbt-duckdb**: run it where the adapter is (the Dagster image), with
  `AWS_SECRET_ACCESS_KEY` and `EKOS_LH_POLARIS_CLIENT_SECRET`.
- **Gold proposal branches are named by the description only**: switching the gold engine reuses the old
  engine's proposal until the branch is deleted (open).
- **Commit of 23,780 new objects took 26 minutes** (the first commit with PHP); later commits skip what is
  already in the ledger.

---

## Files Changed

| Repository / file | Change |
|---|---|
| EKOS `ekos/crates/common/src/lib.rs` | `PIPELINE_LOGIC_VERSION` 12 |
| EKOS `ekos/crates/kir/src/interaction.rs`, `cli/src/commands/interaction.rs` | `PhpSymbol` components |
| EKOS `ekos/docs/rfcs/0325-dolibarr-reference-estate.md`, TODO, CLAUDE.md | RFC 0325 |
| ekos-lakehouse `crates/silver/src/lib.rs` | reserved words quoted; no key test across types |
| ekos-lakehouse `crates/gold/src/lib.rs` | sum reconciliation tolerance |
| ekos-lakehouse `crates/bronze/src/mode.rs`, `Cargo.lock`, `deploy/trino/catalog/dolibarr.properties` | test fix, EKOS pins, catalog |
| ekos-cdc `crates/cdc-sink-iceberg/src/lib.rs` | catalog sign-in renewal |
| ekos-lakehouse-dolibarr | stack, scripts, marts, results, estate docs |
