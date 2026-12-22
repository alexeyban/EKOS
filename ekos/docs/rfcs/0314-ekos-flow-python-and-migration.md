# RFC 0314: ekos-flow Python steps, and moving from Dagster or Airflow

**Status:** accepted (2026-12-22, by the owner).
**Program:** RFC 0299, Phase 5 ("RFC 0285" in the plan of 2026-12-20). Plan subtasks P5.15 (the Python SDK and the
`python` step), P5.16.
**With:** RFC 0312 (the core), RFC 0313 (workflows).

## 1. Problem

Some steps are neither SQL nor a catalogue command: a call to a partner's API, a file to fetch, a check written in
pandas. And teams arrive with pipelines already in Dagster or Airflow, beside the ones EKOS generated. ekos-flow must
run both without becoming a Python orchestrator.

## 2. Python steps

```python
from ekos_flow import step, Context, Result

@step
def fetch_rates(ctx: Context) -> Result:
    rates = requests.get(ctx.params["url"], timeout=30).json()
    with ctx.connection("finance") as cur:          # resolved by the orchestrator, never written in the workflow
        cur.executemany("INSERT INTO staging.rates VALUES (%s, %s)", rates.items())
    return Result(rows_written=len(rates), messages=["rates for " + ctx.run.date])
```

```yaml
  - id: rates
    python: steps/rates.py:fetch_rates
    params: { url: "https://example.test/rates" }
    connections: [finance]
```

- **A subprocess, always.** ekos-flow starts the step's interpreter with a JSON context on standard input (run, step,
  attempt, parameters, the named connections resolved to credentials through the vault integration) and reads a JSON
  result on standard output (rows written, checks, messages). No orchestrator code runs in the Python process.
- **The SDK** (`ekos-flow` on PyPI, Apache-2.0 or MIT as the repository) is the decorator, the two dataclasses and
  the protocol: a few hundred lines with no dependency on the scheduler's version. A step written against protocol
  version 1 runs on any ekos-flow that speaks it; the version is in the context.
- **The interpreter** is the workflow's `python:` setting or the project's, pinned by path; ekos-flow does not install
  packages.
- A `python` step is not idempotent unless the workflow says so (RFC 0312 §4.2). Its output and log are recorded like
  any step's; a result that is not valid JSON fails the step with the text received.
- Credentials reach the process only through the context, never the environment, and are redacted from its log
  (RFC 0043's patterns).

## 3. Coming from Dagster or Airflow

| What a team has | What to do | How |
| --- | --- | --- |
| An EKOS-generated Dagster project | switch the profile | nothing to convert: the graph is derived (RFC 0312) |
| Hand-written Dagster assets beside the generated ones | **wrap first, convert later** | a `command` step runs `dagster asset materialize --select <keys> -m <module>` in the team's environment; the assets run on ekos-flow's schedule and their outcome shows in its runs |
| Airflow DAGs | wrap | a built-in `airflow` step triggers a DAG run through Airflow's REST API (`POST /api/v2/dags/{id}/dagRuns`), polls it to the end, and reports its state; credentials by variable name |
| Dagster or Airflow code to rewrite | out of scope in v1 | stated as such in the migration guide |

Wrapped steps are not idempotent unless declared. Their own retries stay theirs; ekos-flow records one attempt per
wrapped run.

**Airflow is not generated** (RFC 0312, F6): RFC 0190 named it as a possible orchestrator; keeping a third
generated project in step with the plan is not worth its upkeep when wrapping covers the teams that have it.

## 4. Tests

The protocol: a step that succeeds, fails, writes invalid JSON, exceeds its timeout, or is killed (the process
counted as lost, RFC 0312 §4.1). Credential redaction in the log. The Dagster wrapper against a two-asset Dagster
project in CI; the Airflow wrapper against Airflow's REST API in a container (gated, like the other live suites).

## 5. Not in scope

Running Python inside the scheduler; installing packages; converting Dagster or Airflow code; Prefect, Kestra or
other orchestrators (a `command` step can call their CLIs).
