# Devlog 387 — RFC 0288 Part B: MySQL sandbox, tables from the ETL itself, the CCAFS pilot pack (S12)

**Date:** 2026-12-09
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

The last slice of the Talend/Pentaho completion plan (RFC 0278). The third pilot, CCAFS's
`cgiar_result_dashboard`, is Pentaho on MySQL and ships its ETL alone, with no schema, data or configuration. To
verify it:
- the Pentaho sandbox gained MySQL;
- `gen-inputs --create` builds the tables a project needs from its own transformations;
- verify hands the translation the run's catalog;
- `migrate run --sandbox` starts the run itself.

Of its 194 transformations, 129 ran to their end. 22 tables compare equal, and 18 differ. 17 of the 18 are one
translator defect the run found. All three pilot packs are now public in ekos-lakehouse `docs/demos/`. The code
is in ekos-lakehouse (devlog_44).

---

## RFC 0288 Part B

### Problem / motivation

The owner chose a real MySQL sandbox for CCAFS over a pack without proof. But the sandbox ran only PostgreSQL,
and the data generator traced only single-table queries; most CCAFS queries are joins. Nothing in the repository
says what its tables contain.

### What was built

| Component | Where |
|---|---|
| MySQL engine in the Pentaho runner (Connector/J pinned, settings in the manifest) | lakehouse `scripts/pentaho-sandbox/run.py` |
| `gen-inputs --create`: tables per connection's database, `create.sql` per engine | lakehouse `pentaho_verify.rs` |
| Rows from query text (join domains, filter literals, numeric types) | lakehouse `sql_fixture.rs` |
| Tables from Kettle steps (Table output fields, `SELECT *`, Dimension lookup/update) | lakehouse `kettle_tables.rs` |
| The run's catalog to the translation | lakehouse `pentaho_verify.rs::prepare_with` |
| `migrate run --sandbox` | lakehouse `migrate_cmd.rs` |

### Decisions

- **Whole cubes as entries.** Each cube job's transformations run in the job's own order, not the jobs
  themselves. The jobs read a config CSV that is not in the repository and end in a Snowflake/S3 migration.
  `scripts/pentaho-sandbox/ccafs.json` records why.
- **Never invent the source database's logic.** MARLO's stored functions are not stubbed. The transformations
  that need one fail, and the pack says so.
- **A repeated key in a type 1 dimension stays a reported difference.** Kettle keeps the last row by arrival
  order, which SQL does not have, so the translation needs a decision rather than a guess.

---

## Knowledge Captured

- **Re-verify every earlier run after a translator change.** A fix to the dimension end date made CCAFS agree
  but took SICONV from 4 to 2 equal tables. MySQL `DATETIME` had rounded `.999` up; the sandbox now creates
  `DATETIME(3)` and the translator is unchanged.
- **Trino refuses text compared with a number; MySQL casts.** The tables a sandbox creates must carry numeric
  types wherever the queries compare a column with a number.
- **The catalog fixed more than CCAFS.** With the run's source catalog given to the translation, TPC-DI builds
  62 models where it built 41.

---

## Files Changed

| File | Change |
|---|---|
| `ekos/docs/rfcs/0288-migrate-run-and-pilot.md` | Part B result |
| `TODO.md`, `CLAUDE.md`, `docs/generated/ekos-self-documentation.html` | S12 done, follow-ups |
