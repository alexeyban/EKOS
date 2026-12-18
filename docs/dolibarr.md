# A PHP / MySQL application, end to end: Dolibarr

[Dolibarr](https://github.com/Dolibarr/dolibarr) ERP / CRM 24.0.4 (PHP) on MySQL 8.4, taken from source code to
business questions answered in Superset with EKOS, ekos-lakehouse and ekos-cdc. Everything here was measured on
one laptop on 2026-12-18 (RFC 0325), on Dolibarr's own demo company plus activity generated through its REST API.
No metered model was called.

| Step | Command | Result |
|---|---|---|
| Compile | `build`, `recover`, `resolve`, `compile`, `commit` | 4,122 PHP files, 440 live tables; a second run on unchanged input writes 0 objects |
| Document | `docs generate --layout estate` | 576 pages; "Writers and readers" names the PHP components behind each table |
| Review | `workflow status`, `conflicts list` | 303 conflicts and 16 identity pairs wait for a person; not signed off |
| Plan | `lakehouse cdc preflight`, `lakehouse plan` | change data capture for 431 of 440 tables, 9 loaded in full, with the reason |
| Stream | `lakehouse cdc run` | one invoice: five versions in bronze, each at its binlog position |
| Reconcile | `lakehouse reconcile` | 440 of 440 green; a planted difference found on all 249 tables with rows |
| Silver | `lakehouse run` | 440 models; 2,751 tests pass, 13 warn, 1 fails (a real orphan in the demo data) |
| Gold | `lakehouse gold publish` | 3 marts on DuckDB, 6 of 6 measures equal to silver |
| Ask | Superset's Ask on `qwen2.5-coder:3b` (Ollama) | right, refused and wrong answers: see below |
| Trace | `lakehouse trace --mart sales_by_product_month --measure sales` | mart → silver → bronze → column → the three PHP methods that set it |

## What to know before you try it

- **Add a column in the right order.** A value written to a new column before bronze has it is left out by the
  stream and not sent again. Run `lakehouse sync`, restart `lakehouse cdc run`, then use the column.
  `lakehouse reconcile` reports a dropped value as `diverged`
  ([ekos-lakehouse `docs/cdc.md`](https://github.com/alexeyban/ekos-lakehouse/blob/main/docs/cdc.md)).
- **Batch tables lag.** A table the stream cannot carry (a spatial column, no primary key) is `diverged` until
  its next load. That verdict is correct.
- **A checked query can still be the wrong query.** Asked for "Sales by customer this year", the 3B model once
  wrote a join that could count rows twice, which EKOS refused, and once filtered from the start of *last* year,
  which ran. The checks compare a query with the schema, not with the question. Read the SQL shown beside the
  answer.
- **Money in `DOUBLE` columns** is not compared by value in bronze; the marts' sums are compared with silver within
  a relative 1e-9.
- **Where `lakehouse sync` runs needs the ekos-cdc binary** (a Dagster container, for instance). Without it the
  preflight cannot run, and the recorded plan says `full` for every table.

## Open

Sign-off of the source model by a person; re-reading one table on MySQL (ekos-cdc's incremental snapshots cover
Oracle); a value comparison for floating-point columns. The list is in
[RFC 0325](../ekos/docs/rfcs/0325-dolibarr-reference-estate.md).
