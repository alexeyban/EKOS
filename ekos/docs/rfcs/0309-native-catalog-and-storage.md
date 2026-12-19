# RFC 0309: catalog and storage of the native engine

**Status:** proposed (2026-12-19), waiting for acceptance.
**Program:** RFC 0299, Phase 4, subtasks P4.16, P4.17. **With:** RFC 0308.

## 1. Decision (D2, N3)

Three ways to keep the catalog, one trait:

| Catalog | For | State in the spike |
| --- | --- | --- |
| **Lakekeeper** 0.15.3 | servers; the default in the compose file | every write case passes; stale commits refused |
| **Embedded** SQLite or the project's PostgreSQL | one binary, a laptop | register, commit, and a refused race pass on SQLite |
| **Polaris**, or any Iceberg REST catalog | existing deployments | every write case passes |

The engine's own commit (RFC 0308 §4) goes through one method per catalog. For REST it is the standard commit
endpoint. Embedded, it is a new metadata file and a compare-and-swap on the table's row, in the
`iceberg_tables` layout that iceberg-rust and PyIceberg use.

## 2. Rules learned

- Lakekeeper refuses a PostgreSQL database that is not UTF-8. The sandbox's server runs with `LANG: C`, so a
  plain `CREATE DATABASE` there is SQL_ASCII. Create its database with `ENCODING 'UTF8' … TEMPLATE template0`.
- A partition spec must carry `spec-id` in a create request. iceberg-rust leaves it out when it is unset, and
  Polaris answers a bare 400.
- The sandbox's Polaris keeps its catalog in memory: recreating it loses every table name. Lakekeeper and the
  embedded catalog do not, which closes an open item of RFC 0325.
- Lakekeeper runs without sign-in by default. The compose file binds it to loopback, and any other deployment
  sets its OIDC provider.

## 3. Moving a catalog

`lakehouse catalog move --to <catalog>` registers each table's current metadata file. No data is rewritten: the
spike registered a 1,950-row table with delete files and went on writing to it. It is a dry run unless
`--apply`. **One catalog at a time owns a table.** Two catalogs that both commit to one table lose each other's
snapshots, so the command records the owner as a table property, and the engine refuses to write a table whose
property names another catalog.

## 4. Storage

`object_store`-style access to S3, Azure Blob, GCS or a local directory. **RustFS 1.1.0** is the compose file's
default; the write cases pass on it. It was released the day before the spike, so the version is pinned and
SeaweedFS stays a documented alternative until the equivalence runs are done. Credentials come from the
environment and the vault integrations (RFC 0232), never from a file in the pipeline repository.

## 5. Size

Idle or lightly used, in the spike: Lakekeeper 28 MiB, RustFS 56 MiB; Polaris 579–956 MiB, SeaweedFS
175–414 MiB. These are single readings, not the measurement of P4.23. Lakekeeper also needs PostgreSQL.

## 6. Tests

The write cases of `spikes/native-engine` become the engine's live suite and run per catalog: Lakekeeper and
embedded on every change, Polaris once per release. Not tested yet: Lakekeeper with sign-in, vended
credentials, Azure and GCS.
