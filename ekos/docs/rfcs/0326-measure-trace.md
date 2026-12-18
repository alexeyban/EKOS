# RFC 0326: Trace a measure from a chart to the code that writes it

**Status:** accepted (2026-12-18). **Implements:** RFC 0325 P3.C12 (the Dolibarr plan's "trace view").
**Builds on:** RFC 0195 (gold from descriptions), RFC 0228 (marts), RFC 0248 §2.4 / RFC 0258 (dashboards from
terms), RFC 0192 (bronze reconciliation facts), RFC 0193 (silver column lineage in the ledger), RFC 0210 (schema
history), RFC 0324 (PHP footprints). **Lives in:** ekos-lakehouse (`lakehouse trace`); nothing changes in EKOS.

## 1. Problem

Every layer already records where its numbers come from, but in a different place: a dashboard's bundle names
the mart column and the term it was compiled from; the mart's description resolves the term to a source column;
the ledger holds silver's column lineage, the source catalog, the PHP statements that write each table and the
migration scripts that changed it; bronze's reconciliation is a fact. A person who doubts one number on a chart
has to visit six places. The plan asks for one view: *one measure from chart to mart, silver, bronze, source
column, PHP writer, migration script*.

## 2. Command

```
lakehouse trace --mart <mart> --measure <name> [--json]
lakehouse trace --dashboard <key> --chart <title> [--measure <name>] [--json]
```

Class `read`: it reads the pipeline repository, the deployed plan, the state directory and the ledger (read-only).
No connection to the source, the lakehouse or Superset; no model call.

## 3. The hops

Each hop names what it is, the evidence (a file and line, a ledger object, a fact with its time) and a status:
`verified` (a recorded check says so), `stated` (a file or the ledger says so, nothing checked it), or `missing`
(the link is expected and is not there — shown, never filled in).

| # | Hop | From | Verified by |
|---|---|---|---|
| 1 | Chart | the bundle `dashboards/<key>.yaml`: Superset chart and dataset ids, the term record `served_by` | the bundle's `reconciled` (chart totals vs silver) |
| 2 | Mart column | the committed description, resolved against the plan: the term as written, its rule, the filters | the last mart reconciliation's totals for this measure |
| 3 | Silver column | the ledger's dbt model `column_lineage` (EKOS's dbt analyzer over the generated project) | — (`stated`; `missing` when the model or the column is not in the ledger) |
| 4 | Bronze column | the plan's mapping: source type → Iceberg type, the rule, lossiness; the table's load mode | the latest bronze reconciliation fact (verdict, control fired) |
| 5 | Source column | the live catalog's `Table` (type, nullability, comment) and the script that creates the table (path, line) | — |
| 6 | Writers | every code object whose recorded SQL writes the table: an `UPDATE` whose `SET` names the column, an `INSERT` whose text names it, or the table only (column not named: `INSERT … SELECT *`, a column list built at run time) | — |
| 7 | Schema history | `SchemaChange` objects on the table that name the column, oldest release first | — |

A measure over a table (`count of llx_facture`) has no column: hops 3–5 and 7 are about the table, hop 6 lists
the table's inserts and deletes.

## 4. Rules

- **Nothing is guessed.** A writer is matched by the table name its statement resolved to at recover (the
  object's `writes`) and by the column as the statement states it. A column a statement does not name is
  reported as "table only", never as a writer of the column.
- **Bounded.** At most 20 writers and 20 changes are listed, with the total.
- **Deterministic.** Hops and lists are sorted; the same ledger and repository give the same output.
- **Read-only.** The ledger is opened read-only; the command writes nothing, not even a fact.

## 5. Not in scope

The console page (a panel over `--json` is possible with RFC 0198 pages), dimensions and filters (each could
be traced the same way: the command traces measures), joins through application-model keys (RFC 0325 §5).
