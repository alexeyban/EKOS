# RFC 0322 — SQL Server as an EKOS Lakehouse source engine

**Status:** Accepted (2026-12-17)
**Depends on:** RFC 0190 (Lakehouse), RFC 0216 (Oracle as a source, the pattern followed here),
RFC 0255 (the source-engine seam), RFC 0303 (the `cdc` load mode), RFC 0305 (ekos-cdc's SQL
Server connector), RFC 0321 (T-SQL)
**Closes:** exit criterion 4 of the Data Platform program's Phase 2 (RFC 0299): `lakehouse plan`
proposes `cdc` for SQL Server tables.

## 1. Problem

ekos-cdc streams SQL Server into Iceberg bronze identically to Debezium (RFC 0305), and EKOS reads
a SQL Server catalog and its T-SQL (RFC 0252, 0321). ekos-lakehouse has two source engines,
PostgreSQL and Oracle: a SQL Server database cannot be planned, loaded, reconciled or streamed.
The Phase 2 AdventureWorks demo had to write its own reconciliation script for that reason.

## 2. Decision

A third built-in engine, `sqlserver`, through RFC 0255's seam, in the shape RFC 0216 gave Oracle.

| Piece | Where | What |
|---|---|---|
| `SqlServerSpec` | lakehouse `bronze/engine.rs` | engine name, type map, watermark types, capabilities |
| type map | lakehouse `bronze/typemap_sqlserver.rs` | (SQL Server type, connector type) → Iceberg type, lossiness, compare rule; table in §3 |
| `SqlServer` provider | lakehouse `lakehouse-ext/engines.rs` | the connection is the project's `[[databases]]` entry (`kind = "sqlserver"`), as for Oracle |
| `Source` | lakehouse `lakehouse-ext/source_sqlserver.rs` | the catalog from `sys.*` through EKOS's read-only session (`ekos-plugin-sqlserver`), connector types from Trino's `information_schema` |
| canonical form | EKOS `migrate-validate/sqlserver.rs` | `Dialect::Registered(&SQLSERVER)`, RFC 0255's seam as DuckDB uses it; proven by the conformance kit on SQL Server 2022 |
| reader | EKOS `plugins/sqlserver/reader.rs` | `EngineReader` over the session: every query in a transaction that is rolled back |
| `cdc` | lakehouse `bronze/cdc.rs`, `lakehouse-ext/cdc.rs` | a SQL Server `CdcTarget` rendering ekos-cdc's SQL Server configuration; the quiesce reads an LSN |

### 2.1 The canonical form

Every canonical value is UTF-8 `varchar` with the collation `Latin1_General_100_BIN2_UTF8`
(SQL Server 2019 and later): `HASHBYTES` hashes bytes, so UTF-16 would never match Trino, and the
database's case-insensitive collation would order V2's `min` / `max` differently from Trino. A
`datetime` is rendered through `datetime2(3)` (chosen at run time with `SQL_VARIANT_PROPERTY`),
because JDBC — and so Trino and the batch load — reads `.997` where `CAST(datetime AS
datetime2(6))` gives `.996667`. The bucket sum is cast to text: the driver renders a scale-0
`decimal` as `….0`.

### 2.2 The `cdc` mode for SQL Server

`lakehouse plan` proposes `cdc` for a table when the settings name a capture user
(`[extensions.lakehouse.cdc] user`), the table has a primary key, no column is of a type ekos-cdc
does not carry (`geography`, `geometry`, `hierarchyid`, `sql_variant` — the connector's
`UNSUPPORTED` list), and ekos-cdc's preflight passes (CDC enabled on the database and the table,
the agent running, the grants). The rendered configuration is RFC 0305's:
`connector.class=io.debezium.connector.sqlserver.SqlServerConnector`, `database.names`, the host
and port of the `[[databases]]` entry, `table.include.list=schema.table`, the Iceberg sink as for
Oracle with namespace `<prefix>{schema}`. Reconciliation waits until ekos-cdc's stored
`commit_lsn` reaches the source's `sys.fn_cdc_get_max_lsn()`, as it waits for an SCN on Oracle.

## 3. Type map

| SQL Server | connector | Iceberg | lossiness | compared as |
|---|---|---|---|---|
| `bit` | boolean | boolean | exact | bool |
| `tinyint`, `smallint`, `int` | smallint / integer | integer | exact / widening | int |
| `bigint` | bigint | bigint | exact | int |
| `decimal(p,s)`, `numeric(p,s)` | decimal(p,s) | decimal(p,s) | exact | decimal(s) |
| `money`, `smallmoney` | decimal(19,4) / (10,4) | same | exact | decimal(4) |
| `real`, `float` | real / double | real / double | exact | not compared |
| `char(n)`, `nchar(n)` | char(n) | varchar, padded to n | as text | text |
| `varchar`, `nvarchar`, `sysname`, `text`, `ntext` | varchar | varchar | exact | text |
| `xml` | varchar | varchar | as text | text |
| `uniqueidentifier` | char(36) | varchar | as text | uuid |
| `date` | date | date | exact | date |
| `time(p)` | time(p) | time(6) | exact; p = 7 rounds | time |
| `datetime`, `smalldatetime` | timestamp(3) / (0) | timestamp(6) | widening | timestamp |
| `datetime2(p)` | timestamp(p) | timestamp(6) | exact; p = 7 rounds | timestamp |
| `datetimeoffset(p)` | timestamp(p) with time zone | timestamp(6) with time zone | exact; p = 7 rounds | timestamp, UTC |
| `binary`, `varbinary`, `image`, `rowversion` | varbinary | varbinary | exact | bytes |
| `hierarchyid`, `geography`, `geometry` | varbinary | varbinary | as text (the type's binary form) | bytes |
| `sql_variant` | — | refused | | |

A user-defined alias type (`dbo.Name`) is its base type.

## 4. Not in this RFC

- Windows (Kerberos) and Entra ID logins for the lakehouse session (EKOS reads SQL logins).
- Incremental snapshots of SQL Server tables from the lakehouse (`lakehouse cdc resnapshot` is
  Oracle's signal table today).
- The installer's one-step SQL Server source (`lakehouse install --source` writes PostgreSQL).
