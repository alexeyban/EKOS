# RFC 0311: the SQL endpoint — PostgreSQL wire protocol over the native engine

**Status:** accepted (2026-12-19, by the owner).
**Program:** RFC 0299, Phase 4, subtasks P4.14, P4.15. **With:** RFC 0308.

## 1. Decision

`ekos-lake serve`: the catalog's tables, read-only, over the PostgreSQL wire protocol with `pgwire` 0.40,
`arrow-pg` and `datafusion-pg-catalog` 0.18 (amended 2026-12-20: not `datafusion-postgres`'s own server, §3).
Arrow Flight SQL is on `arrow-flight` for the same reasons: the library named here has no limits and takes Substrait
plans past any check of the SQL. Arrow Flight SQL second, with `datafusion-flight-sql-server` 0.4.18.

## 2. What the probe found

`psql` connects, lists schemas, describes a table and reads decimals, booleans and timestamps correctly. The
process used 108 MiB with 853 tables listed. Four things must be fixed before anyone connects.

1. **It is not read-only by itself.** `COPY (SELECT 1) TO '<path>'` from any client **wrote a file on the
   server's disk**. `SET` is accepted too, the memory limit included. Tables were safe in the probe only
   because its provider cannot write.
2. **Superset cannot browse it.** SQLAlchemy fails on `version()`. With that replaced, reading schemas,
   columns and primary keys still fails: a `LIKE … ESCAPE`, `pg_get_serial_sequence`, an `unnest` over
   `pg_catalog`. Listing 849 tables works and takes 5.3 s, because every table is loaded from the catalog.
3. **Wrong answers without an error.** `to_char(d, 'YYYY-MM')` returns the text `YYYY-MM`: DataFusion's
   formats are strftime's. `to_timestamp` with a PostgreSQL format is an error, and Superset's time filters use it.
4. What already works: `::` casts, `ILIKE`, `FILTER`, `percentile_cont`, `date_trunc`, intervals, bound parameters.

## 3. Design

- **Queries only, decided on the plan.** A statement is planned with DDL, DML and statements off, and the
  logical plan is walked: anything that writes, copies or changes a setting is refused by name. A short list of
  session `SET`s that drivers send is accepted and kept in the client's session, never in the shared one.
  No file or URL can be named as a table. The negative tests come first, and each must fail when its check is
  removed.
- **The server is ours.** `datafusion-postgres`'s serves in the clear when its certificate cannot be read, gives
  every client one session, limits planning and not running, and makes a subquery on the outer row NULL. Its
  rewrites are used only for statements that read nothing but the catalog.
- **Sign-in is required.** SCRAM passwords (client certificates are not built), TLS outside loopback. There is no default
  user, and the endpoint refuses to start without one. Roles allow schemas (`bronze_*`, `silver_*`, `gold`);
  masked columns are masked in silver, so a BI role does not get bronze.
- **Limits** per role: memory, run time, concurrent queries. Queries run on threads of their own, and a join looks
  at its condition whether it was stopped: without both, one join on `a < b` held every client and outlived its limit.
- **PostgreSQL functions:** `version()`, `to_char`, `to_timestamp` and `to_date` with PostgreSQL formats, and the
  `pg_catalog` functions SQLAlchemy and DBeaver call. A format that is not supported is an error, never text.
- **The catalog is listed from a cache** with the column types, refreshed on an interval and after a run.

## 4. Scope of Superset

Dashboards stay on DuckDB gold in this phase. The endpoint is for exploring bronze and silver. The exit test
is Superset's own SQL: its dataset dialog, every time grain of its PostgreSQL dialect, and the filters, each
answer compared with PostgreSQL 16 on the same rows.

## 5. As built (2026-12-20)

160 questions asked of PostgreSQL 18 and of the endpoint over Pagila: 127 equal, 8 equal to the digits shown, 8
errors on both, 6 differ for a reason that is written down, 11 refused here. A real Superset 4.1.1 over TLS: dataset
dialog, every time grain, filters, SQL Lab. SQLAlchemy 1.4 and 2, the JDBC driver, `psql`, and the catalog queries of
DBeaver, Metabase, Grafana and pgAdmin. Differences are in ekos-lakehouse's `docs/sql-endpoint.md`.

The comparison found two ways the engine itself lost rows, in iceberg-datafusion's and in DataFusion's handling of a cast
in a condition (RFC 0308 §5). PostgreSQL's meaning was added where DataFusion gave another answer without an error:
integer overflow, `sum` of `bigint`, division by zero, rounding, `AT TIME ZONE`, a date and an interval, values as text.

## 6. Not tried yet

The DBeaver program itself, ODBC, client certificates, many clients at once.
