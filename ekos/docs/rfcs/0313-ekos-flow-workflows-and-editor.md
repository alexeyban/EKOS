# RFC 0313: ekos-flow workflows and the visual editor

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299, Phase 5 ("RFC 0284" in the plan of 2026-12-20). Plan subtasks P5.15 (the `sql` and
`command` steps), P5.19, P5.20.
**With:** RFC 0312 (the core), RFC 0314 (`python` steps).
**Extends:** the workflow decisions of 15 Dec 2026: YAML files in the pipeline repository, several workflows per
pipeline, joins on "all" or "any" of the preceding steps, a free SQL step, approval off by default.

## 1. Problem

RFC 0312's asset graph says what depends on what, and nobody edits it. People still need to say what should happen
*around* it: refresh one mart at month end and archive it, notify someone when it fails, wait for a person before
publishing a dashboard. Today that is Dagster code a person adds beside the generated project, which `generate` may
not touch and nobody reviews with the plan.

A **workflow** is that: a file in the pipeline repository that selects assets and adds steps, reviewed like any other
change to the repository. It never redefines how an asset is built.

## 2. The format

```yaml
name: month-end-close
trigger:
  cron: "0 2 1 * *"
  timezone: Europe/Belgrade
steps:
  - id: refresh
    assets: { select: "gold.receivables_by_age", upstream: true }
  - id: snapshot
    sql: |
      CREATE TABLE gold_archive.receivables_{{ run.month }} AS
      SELECT * FROM gold.receivables_by_age
    engine: gold
    needs: [refresh]
  - id: notify_ok
    command: lakehouse alert --message "Month-end marts published"
    needs: [snapshot]
  - id: notify_failed
    command: lakehouse alert --message "Month-end close needs attention"
    needs: [refresh, snapshot]
    join: any
    when: failed
  - id: publish
    assets: { select: "dashboards.finance" }
    needs: [snapshot]
    approval: required        # off unless stated
```

- Files live in `workflows/*.yaml`. `generate` writes `workflows/default.yaml` (sync, bronze, silver, tests,
  reconcile, gold, health) and never overwrites a file it did not write (a marker in the file says it is generated).
- **Steps:** `assets` (a selection with `upstream` / `downstream` closure, materialised by RFC 0312's built-in kinds),
  `sql`, `command`, `python` (RFC 0314). `needs` lists preceding steps; `join: all` (default) or `any`; `when:
  succeeded` (default), `failed` or `always`.
- **Triggers:** `cron` with `timezone`; `after: <workflow>`; `freshness` on a selected asset; `manual` only. Several
  triggers may be listed.
- **Templating** is limited to the run's own values (`run.id`, `run.date`, `run.month`, `run.commit`) and the
  workflow's `params`; no expressions, no environment variables (a credential is named by its variable, never
  written).
- `idempotent: true` on a `sql`, `command` or `python` step allows automatic retry (RFC 0312 §4.2).
- `approval: required` stops the step until a person with the review role approves it in the console; the approval
  is a ledger fact with their name. Agents cannot approve.

## 3. Rules

1. A workflow may **select** assets; it cannot change how an asset is built. A model's SQL changes through the plan
   and `generate`, not through a workflow.
2. A **`sql` step** runs through the guarded executor (RFC 0311's plan walk on the native profile; the read guard and
   the dialect checks of `ekos sql check` on Trino and DuckDB) and may write only to the schemas the workflow
   declares in `writes:`, which must not be a bronze, silver or gold schema the plan owns.
3. A **`command` step** runs only a command in the allowlist: the console's catalogue (RFC 0186) classes `read` and
   `write` of `ekos-lakehouse`, plus `lakehouse alert`. No shell; arguments are passed as a list.
4. **Validation** (on save, on `generate`, and before every run) rejects: a cycle; an unknown asset or step; a step no
   trigger reaches; a `sql` step writing outside `writes:`; a `command` outside the allowlist; a template name that
   does not exist. Every fault is reported at once, with its line.
5. **Saving is a commit.** Under `require-plan-approval` (RFC 0226) it is a branch and a pull request, merged by a
   person, like a change proposal.
6. A workflow run is an RFC 0312 run: the same events, states, facts and recovery. A step the workflow adds has the
   kind `sql`, `command` or `python`, and is recorded like any other.

## 4. The editor

A console page on React Flow (`@xyflow/react`, MIT; a new dependency of the console, whose graph view uses
`react-force-graph-2d`), in the spirit of Oracle Data Transforms' workflow editor:

- steps are nodes, `needs` are edges; the join is shown on the node; success, failure and always paths in different
  line styles;
- a side panel edits the selected step; the asset graph is available as a read-only backdrop to pick assets from;
- **the canvas and the YAML are two views of one file.** Every canvas action is an edit of the YAML; positions live in
  a sidecar `workflows/.layout/<name>.json`, so the YAML stays clean; a file edited by hand opens on the canvas
  without loss (a step without a position is placed automatically). A test holds the round trip: parse → render →
  serialise gives the same YAML, for every workflow in the test corpus and for generated random ones;
- a run overlays step states on the same canvas;
- **save** makes the commit or the pull request of rule 5; validation errors are shown on the nodes.

## 5. Console pages (RFC 0312 §9 and this RFC)

Asset graph with states; runs; a run's steps and live logs; schedules and sensors; workflows (list, editor, runs);
launch and cancel for the write role; approve for the review role. The pages read ekos-flow's HTTP API; their
authorisation goes through the console's roles (`authz.authorize`), and each new route is listed in the route test.

## 6. Tests

Parser and validator: a corpus of valid workflows and one invalid workflow per rule, each rejected with the right
message. Execution: joins (`all`, `any`), `when` paths, approvals (a run waits, a person approves, it goes on; an
agent's token is refused), a `sql` step writing outside `writes:` refused before it runs. Editor: the round trip
above; Playwright on the console page.

## 7. Not in scope

Loops and dynamic fan-out; partitions (RFC 0312, F3); workflows that span pipelines; a plugin API for new step kinds
(the closed set of RFC 0312 §4 plus `python` is the extension point).
