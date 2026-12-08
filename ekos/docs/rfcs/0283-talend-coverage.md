# RFC 0283 — Talend coverage: generic JDBC, custom routines, multi-statement SQL

**Status:** Accepted (2026-12-08)
**Umbrella:** RFC 0278 (slice S7, plan items C3–C5)
**Builds on:** RFC 0262–0264 (the Talend reader and catalogue), RFC 0267 (`talend-rel`: Java expressions, routines,
`Op::Statement`), RFC 0280 (`SqlEngine`, `source_sql::to_trino`, the live Trino oracle), RFC 0281 (`etl-verify`).
**Code:** EKOS `crates/talend` (catalogue); `ekos-lakehouse` `talend-rel` (engine resolution, routines, statements),
`tools/corpus-eval`. The lakehouse's `ekos-talend` pin moves to the EKOS commit.

## Problem

The scoreboard of 8 December 2026 (S6) translates 2 048 of 3 520 Talend data components (58 %). Three causes
named by the plan account for 593 of the gaps in corpus projects:

| Item | Gap today (components, corpus role only) | Where |
|---|---|---|
| C3 generic JDBC | `tJDBCInput` 154, `tJDBCOutput` 96, `tJDBCSP` 1: "(unknown) has no relational lowering yet" | oVirt DWH 240, AODN 11 |
| C4 routines | 182 "routine `…` is not in the catalogue": custom 109 (5 routines), system and JDK 73 | AODN 163, oVirt 22, Cookbook 4, Getting Started 1, Orion 1 |
| C5 multi-statement SQL | 55 "N statements in one component" | AODN 55 |

oVirt DWH translates **81 of 389** components (21 %); the plan's target is 70 %.

What the corpus actually holds, measured for this RFC:

- **JDBC.** All 240 oVirt components are on a `tJDBCConnection` whose `URL` is `context.ovirtEngineDbJdbcConnection`
  (or `…HistoryDb…`), whose default is `jdbc:postgresql://…`. The 11 AODN ones read an Access file
  (`jdbc:jstels:mdb:`). The reader classifies none of them: `JDBC` is not in the catalogue's engine list.
- **Routines.** The plan's bar was "a routine whose body is one return expression". The corpus has 17 distinct
  custom routine files with 53 public static methods; **3** have such a body, and two of those only call another
  overload. The bodies that are behind the gaps are:

  | Routine (uses) | Body |
  |---|---|
  | `ArgoUtils.makePoint` (51) | builds a `org.talend.sdi.geometry.Geometry` — no Trino type in the lakehouse |
  | `NetCDFUtils.addDays` 4 args (31), 3 args (5) | `try { null guard; FastDateParser(format, UTC).parse; addDays(date, days, round) } catch → throw`; the 3-arg form delegates |
  | `RoutineHistoryETL.startOfDay/Hour/Second` (17) | `Calendar.getInstance(); setTime; set(FIELD, 0)…; getTime()` behind a null guard |
  | `ArgoUtils.parseArgoDate` (4) | `trim().equals("")` guard, `rpad`, `TalendDate.parseDate("yyyyMMddHHmmssZ", …+"+0000")` |
  | `ExternalValidations.ExternalValidateCustomerName` (1) | to be read |

  The system and JDK calls: `StringHandling.EREPLACE` 56, `Float.parseFloat` 8, `TalendDate.getDate` 3,
  `TalendDataGenerator.getFirstName` 3, `Integer.toString` 2, `StringHandling.COUNT`, `Mathematical.INT`,
  `String.format` 1 each.
- **Statements.** The 55 components hold 2–6 statements each: `DELETE` chains (most), `DELETE`/`TRUNCATE` then
  `INSERT`, `UPDATE` chains, one with `ANALYSE`, two starting with a `SELECT`, one with five CTE statements.

## Design

### C3 — generic JDBC (EKOS + lakehouse)

**EKOS `catalogue.rs`.** `JDBC` joins `ENGINES` as a generic family (like `DB`): `tJDBCInput` → `db_input`,
`tJDBCOutput` → `db_output`, `tJDBCRow` → `db_row`, `tJDBCConnection/Commit/Rollback/Close` → connection
components; `tJDBCSP` is `db_sp` like every engine's stored-procedure call, which is not lowered. The engine is decided by a new pure
`jdbc_engine(url, driver_class) -> Option<String>`: the JDBC sub-protocol of a literal URL (`jdbc:postgresql:`,
`jdbc:mysql:`, `jdbc:mariadb:`, `jdbc:sqlserver:`, `jdbc:jtds:sqlserver:`, `jdbc:oracle:`, `jdbc:snowflake:`, …),
else the driver class (`org.postgresql.Driver`, …). Anything else (`jdbc:jstels:mdb:`, `jdbc:` alone) is no engine.
`job.rs` passes `URL` and `DRIVER_CLASS` as it passes `TYPE` today. A URL built from context is left to the
lakehouse, which folds it (EKOS stores the parameter, never a value it guesses). Category and logical name change
for these types, so EKOS's assessment rules and estate pages see them as database components; the census counts
are unaffected (they do not count categories), the gated census tests prove it.

**Lakehouse `talend-rel` `connection()`.** When neither the component nor its shared connection has an engine and
either is JDBC, fold `URL` and `DRIVER_CLASS` with `Job::fold` (context defaults) and call `jdbc_engine`. When the
engine came from a context default, the model is at most `rewritten` and carries the note "engine `postgresql` read
from the default of `context.X`; a run that passes another URL reads another database" — the same rule RFC 0268
applies to any value a run can replace. No engine → the gap names the URL as written ("JDBC URL `jdbc:jstels:mdb:`
names no engine the lakehouse reads").

### C4 — routines (lakehouse)

The plan's bar is replaced by a measured one (below). Two mechanisms, both deterministic, both refusing anything
outside what they recognise:

1. **A small Java method reader** (`routine.rs`): a method body is accepted when it is, in order, zero or more
   null/empty guards (`if (p == null) return null;`, `if (p == null || p.isNaN()) return null;`,
   `if (p.trim().equals("")) return null;`), zero or more `final`-like locals assigned once from an expression,
   and one `return <expr>`; optionally wrapped in `try { … } catch (E e) { throw new RuntimeException(e); }`, which
   changes nothing (both engines stop the run on the failure). Calls to another method of the same class are
   inlined (overloads resolved by argument count and type, depth ≤ 4, no recursion). Expressions go through the
   existing Java expression lowering, so every function they use must already be in the catalogue. A body outside
   this shape stays a gap naming the first statement it stops at, not "not in the catalogue".
2. **Recognisers**, like the digest one RFC 0267 has, for fixed shapes the reader cannot express:
   - `Calendar` truncation: `getInstance(); setTime(d); set(F, 0)… ; getTime()` where the cleared fields are a
     suffix of (`HOUR_OF_DAY`, `MINUTE`, `SECOND`, `MILLISECOND`) → `date_trunc('day'|'hour'|'minute'|'second', d)`,
     with the note that Java truncates in the JVM's time zone (the plan's runner zone, as the run sets it);
   - `FastDateParser.getInstance(fmt)` + `setTimeZone(UTC)` + `parse(s)` with a literal `fmt` → the
     `parse_datetime` lowering `TalendDate.parseDate` already has;
   - `Math.round(x * 24.0 * 60 * 60 * 1000)` added to `d.getTime()` and `new Date(ms)` → `d + interval` in
     milliseconds, rounded half up as `Math.round` does (`floor(x + 0.5)`), and the `nearestSecond` branch only when
     the flag is a literal at the call.

   `makePoint` stays a gap with the reason "returns a `Geometry`, which the lakehouse has no type for".

**System routines and JDK calls** join the catalogue where Trino has a checked equivalent: `StringHandling.EREPLACE`
(= `String.replaceAll`) only with a literal pattern and replacement whose regular-expression features are in a
listed subset that Java and Trino's `regexp_replace` treat alike, `Float.parseFloat` (`CAST(… AS real)`, with
Java's accepted forms checked), `Integer.toString`, `StringHandling.COUNT`, `Mathematical.INT`. `TalendDate.getDate`
is a run-time value (the clock) and joins the RFC 0285 list; `getFirstName` (random) stays a gap.

**Proof.** A differential test per lowered routine and function: the Java method (the routine's own source, the
Talend system routine from the corpus's `code/routines/system`) is compiled and run in a throwaway
`eclipse-temurin:17-jdk` container with no network, on generated and edge-case inputs (null, empty, NaN, negative
and half-way values, DST dates, patterns' edge characters); the lowered SQL runs in Trino on the same inputs; the
results must be equal. Gated on Docker (`EKOS_RFC0283_JAVA=1`), like the other live suites. No JDK on the host.

### C5 — multi-statement SQL (lakehouse)

`statement()` splits the parsed statements and lowers each as its own `Op::Statement` node of the component, in
the component's order, each noting "statement i of n of the component, run in this order", so the hook order
RFC 0268 places stays the component's order. Rules:

- each statement is lowered as a single one is today; the component's fidelity is the worst of its parts, and the
  first statement that cannot be lowered makes the component a gap naming it ("statement 2 of 3: …");
- maintenance statements that change no rows (`ANALYZE`/`ANALYSE`, `VACUUM`) are dropped with a note — before
  parsing, at top-level `;` found by the SQL tokenizer, because the parser does not read PostgreSQL's `ANALYZE t`;
- a `SELECT` whose result nothing reads is dropped with a note; one that has a row link out stays a gap (a
  `tDBRow` propagating a result set is a different component mode);
- splitting is by the parser, never by `;` in text (a `;` inside a string literal stays).

### Measuring

The scoreboard reruns and `compare` against the committed one must show no project worse. The live Trino oracle
(RFC 0280, `system.query`) runs oVirt's history-database queries in PostgreSQL and through the translation, with
the history schema from `packaging/dbscripts/create_tables.sql` and the views loaded into a throwaway PostgreSQL;
the engine-database queries read views defined in another repository (`ovirt-engine`) and are checked as far as
the scoreboard checks them. Running whole oVirt jobs is S8's runner.

### Not in this slice

`tContextLoad` / `tFlowToIterate` (orchestration, S9), `tJDBCSP`, Geometry, NetCDF and XML components (S10),
`globalMap` run-time values (RFC 0285), running Talend jobs on Linux (S8).

## Tests first

- EKOS: `jdbc_engine` on every sub-protocol and driver listed, on `jdbc:` alone and on context expressions;
  `classify("tJDBCInput", …)` is `db_input`; the census tests (`EKOS_TALEND_CORPUS`, fixtures B–E) unchanged.
- Lakehouse: an oVirt-shaped job (shared `tJDBCConnection`, context URL) lowers to `db_input` / sink models with the
  context-default note; an Access URL is a gap naming it.
- Routines: each recogniser and the reader on the corpus bodies above (read from the fetched corpus, gated) and on
  hand-written negative cases (a loop, a second assignment, a field, a call outside the class, recursion).
- Statements: `DELETE; DELETE; INSERT` → three chained nodes in order; `ANALYSE` dropped; a `;` inside a string;
  a failing second statement names "statement 2 of 3".
- The Java differential suite (gated).

## Exit

| Measure | Now | Bar |
|---|---|---|
| oVirt DWH translated | 81 / 389 (21 %) | ≥ 70 % |
| "N statements in one component" | 55 | 0 |
| custom routine gaps "not in the catalogue" | 109 | 0 — every remaining routine gap names its reason (Geometry: 51) |
| system/JDK routine gaps | 73 | only `getFirstName` and the run-time `getDate` |
| Talend total | 2 048 / 3 520 | higher, `compare` clean |
| `dbt parse` Talend | 99 / 99 | 99 / 99 |
| fixture B `talend verify` | equal | byte-identical report |
| Java differential suite | — | every lowered routine and function equal |

## Result (2026-12-08, devlog_381; lakehouse devlog_38)

| Measure | Before | After | Bar |
|---|---|---|---|
| oVirt DWH translated | 81 / 389 (21 %) | **339 / 390 (87 %)** | ≥ 70 % — met |
| "N statements in one component" | 55 | **0** | 0 — met |
| custom routine "not in the catalogue" | 109 | **0** | 0 — met |
| Talend total | 2 048 / 3 520 | **2 368 / 3 521** (+320) | higher, `compare` clean — met |
| `dbt parse` Talend / Pentaho / Pentaho pg | 99 / 13 / 13 | 99 / 13 / 13 | unchanged — met |
| fixture B–E round-trip pins | — | unchanged | met |
| Java differential suite | — | 58 values over 10 calls, all equal | met |
| system / JDK routine gaps | 73 | 16, each naming its reason | only `getFirstName` and `getDate` — **not met** |

What remains, each with its reason in the report:

- `ArgoUtils.makePoint` (75 uses): "it returns a `Geometry`, which the lakehouse has no type for";
- `ArgoUtils.parseArgoDate` in AODN's `ARGO` copy (4): its `try` catches every exception and returns null — not the
  same function as the parse, so not inlined; `Utility.sha256Digest` (2) the same; `Capitalize.convertToTitleCase`
  (2) builds a `StringBuilder`;
- `Float.parseFloat` (8): a 32-bit float, which the expression types do not have (a double rounds differently) —
  needs a `real` type in `etl-expr`; `StringHandling.COUNT` (1) counts overlapping matches;
  `TalendDate.getDate` (3) is the clock (RFC 0285); `String.format` (1); `getFirstName` (3) is random;
- `ExternalValidations` (1) is a class from an external jar the Cookbook imports, not a routine.

**Found on the way, fixed:**

1. *A database input with a query and no table name read through no connection.* Its tables were never listed, so
   the engine fell back to PostgreSQL and the lakehouse source to the project's own. A MySQL query was rewritten as
   PostgreSQL text (three in Getting Started now carry MySQL's collation note), and AODN's generic `tDBInput` views
   were "read through no connection" (12 gold models of one project enabled now). The tables a query names
   (common table expressions left out) now carry the component's connection.
2. *`StringHandling.CHANGE` was lowered to a plain `replace`*, but Talend's body is `String.replaceAll`, a regular
   expression. `CHANGE` and `EREPLACE` now lower only with a literal pattern and replacement free of regular
   expression characters; anything else is a gap saying so. No corpus or fixture use changed.
3. *An Access file read over JDBC came out `exact` with no engine* (AODN, `jdbc:jstels:mdb:`). It is a gap naming
   the URL.

**Not done here, and why.** The live check of oVirt's history-database queries in PostgreSQL (§Measuring) is not
run: its tables come from `packaging/dbscripts`, but the engine-database views are in another repository, and a
query check on empty tables proves little. Running oVirt's jobs end to end is S8's runner, which needs the headless
build; oVirt is proposed as S8's second project when RFC 0284 is written.

## Decisions (2026-12-08, owner)

| Question | Decision |
|---|---|
| C4 bar | the guarded reader + recognisers and the measured bar above, not the plan's "one return expression" |
| JDK for the differential test | pull `eclipse-temurin:17-jdk` once; run it with no network |
| Engine of a JDBC URL from context | the context default, model at most `rewritten`, with the note |
