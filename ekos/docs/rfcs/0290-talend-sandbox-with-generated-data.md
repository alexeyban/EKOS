# RFC 0290 — Talend `migrate run --sandbox` with generated data

**Status:** Accepted (2026-12-10, owner: "go next", item 2 of the list after RFC 0289)
**Plan:** follow-up of RFC 0288 (S12 Part B), listed in `TODO.md`
**Repository:** ekos-lakehouse (`lakehouse-ext`, `scripts/talend-sandbox`)

## 1. Problem

`lakehouse migrate run <engine> <project> --sandbox <scripts>` starts the sandbox runner itself
(RFC 0288 Part B). For Pentaho, a plan with `"data": "generated"` first runs
`pentaho gen-inputs --create`, so a project runs end to end with no data from its owner.

Talend has every piece, but a person has to chain them by hand. oVirt DWH's run `ovirt-r11`
(RFC 0284) took three manual steps:
1. `run.py --catalog <root> <plan> <catalog.json>`: set up the sandbox databases from the plan's SQL
   and list every relation with its column types;
2. `gen-inputs.sh <root> <plan> <new root> --catalog <catalog.json> --create-in engine`: a new
   project root whose input files and database tables are generated from the jobs' IR;
3. `run.py <new root> <new root>/plan.json <run>`, then `talend verify`.

`migrate run --sandbox` ran only step 3, on the project's own root: with no owner data, a Talend
project could not get a run from the workflow.

Step 2 is also written twice: a shell script (`gen-inputs.sh`, with two embedded Python programs)
around the Rust command. It decides what goes into the new root and rewrites the plan.

**What this does not change:** oVirt has 0 of 16 jobs proven. In `ovirt-r11`, all 90 target
tables were "not verified" because of translation gaps, not missing data:
- tables written by two components (the history tables: `StatisticsSync` appends, `HistoryDelete`
  deletes; the configuration tables: append and closing rows);
- `HistoryDelete`'s run-time date;
- `tLogCatcher` and `tJDBCSP`;
- an ambiguous lookup column (`lk.row35__datacenter_join_id`).
This RFC makes the run reproducible from one command. Proving jobs needs those gaps closed
(RFC 0284's follow-ups).

## 2. Design

### 2.1 One implementation of "a root with generated inputs"

`lakehouse talend gen-inputs <project> --plan <plan.json> --root <project root> --out <new dir>`
does what `gen-inputs.sh` did:
- each entry of `<root>` is linked into `<new dir>`, except the plan's inputs (the first component
  of each `inputs[].from`), which are generated again (files a component reads) or copied (the rest);
- `<new dir>/plan.json` is the plan with run 1 only (run 2's edits name lines of the original
  files), `"data": "generated"` and a `data_why`;
- for each database of the plan:
  - an `@plan/<file>` setup script is copied to `ekos-plan/<file>` beside the new plan;
  - a generated `tables/<database>/create.sql` goes **before** the database's own scripts, which
    may seed the relations it creates;
  - `load` is set to `tables/<database>` when rows were written for it.

`--plan` replaces `--like`. With `--plan`, `--create-in` defaults to the plan's `create_in`.
`gen-inputs.sh` keeps its arguments and becomes a call of this command, so the logic exists once.

Linking needs Unix symlinks. The command refuses on other systems; the sandbox runs only on Linux.

### 2.2 The plan says where unknown relations are created

A relation the jobs read that no setup script defines is created by `create.sql` in one database.
For oVirt, the engine's views live in another repository, so `engine` holds them as tables.

The database is a plan value, `create_in`, with a `create_in_why`. Nothing guesses it: without
it, such relations are listed in `generated.json` as not written, as before.
`talend plan-verify` proposes `"data": null` and `"create_in": null` so a person sees both.

### 2.3 `migrate run --sandbox` for Talend

When the plan says `"data": "generated"`, the workflow runs, for run `n`:
1. `run.py --catalog <root> <plan> <dir>/catalog-<n>.json`;
2. `talend gen-inputs <project> --plan <plan> --root <root> --out <dir>/root-<n> --catalog …`;
3. `run.py <dir>/root-<n> <dir>/root-<n>/plan.json <dir>/runs/r-<n>`, then `talend verify` as before.

Each step is recorded in the ledger (`sandbox-catalog`, `gen-inputs`, `sandbox`), like Pentaho's.
Otherwise the runner runs on the project's own root, unchanged.

## 3. Tests

- **Unit tests** for the plan rewrite:
  - run 1 only;
  - `@plan/` copies;
  - `create.sql` before the database's scripts;
  - `load` only for a database with rows;
  - inputs left out of the links.
- **`gen-inputs.sh` still produces the same root:** fixture B, and oVirt with `ovirt.json`.
- **End to end:** oVirt from an empty workspace, `migrate run talend tos_project --sandbox …`
  with `ovirt.json` (`data: generated`, `create_in: engine`) gives the verify report of
  `ovirt-r11`.

## 4. Result (2026-12-10)

Built in ekos-lakehouse `d0a9631` (devlog_46).

| Check | Result |
|---|---|
| oVirt, empty workspace, one `migrate run … --sandbox` | catalog → generated root → 4 entries + 8 child jobs → verify → pack in 5½ minutes; 0 equal, 0 differ, 90 not verified; 77 models built, 19 failed; 0 of 16 jobs proven, as `ovirt-r11` |
| oVirt's root, command vs script | plan equal, every table file byte-identical |
| Fixture B, `gen-inputs.sh` before vs after | every file byte-identical, plan equal |
| Tests | 586 pass; clippy, fmt clean |

**Found by running:**
- **The workflow handed the runner the wrong root:** the Talend project directory instead of the
  repository that holds it. oVirt's plan paths are relative to the repository, and this path had
  never run, because `ovirt-r11` came in through `--run`. The root is now the observed directory
  that holds the project, as `plan-verify` already used.
- **Indexing a JSON value to modify it** (`plan["databases"]`) added `"databases": null` to
  fixture B's plan, which has a single `database`. Fixed with a test.

**Not changed:** oVirt still proves nothing. Every table is "not verified" for the translation
reasons in §1.
