# TODO — EKOS Development Plan

Status legend: `[ ]` not started · `[~]` in progress · `[x]` done

---

## Phase -1 — RFC Process (pre-code)

**Goal:** Establish architectural contracts for every major subsystem, written just-in-time before the
phase that implements them.

**Context:** EKOS is a novel system with no obvious prior art to copy. Without written RFCs, every
implementation decision becomes a guess that future phases will contradict. RFCs freeze interfaces,
explain trade-offs, and give Claude Code stable contracts to implement against. An RFC is accepted when
it has been reviewed, all open questions are resolved, and the proposed design is consistent with the
overall compiler architecture documented in `ekos.md`.

**Just-in-time authoring:** Do NOT write all eight RFCs before coding starts — for a small team that
is months of design without feedback, and early RFCs would be invalidated by what implementation
teaches. Only the spike, RFC 0001, and RFC 0002 gate the start of coding (Phases 0–2). Every other
RFC must be accepted before *its consuming phase* starts: RFC 0006 before Phase 3, RFC 0003 before
Phase 5, RFC 0008 before Phase 6, RFC 0007 before Phase 7, RFC 0004 before Phase 9, RFC 0005 before
Phase 10.

**Inputs:** `ekos.md` (vision + architecture), `ekos_todo.md` (roadmap), this TODO.

**Outputs:** `docs/rfcs/` directory containing one Markdown file per RFC, each accepted and merged
before its corresponding implementation phase begins.

**Validation:** Every RFC file exists, contains all required sections (Motivation, Design, Alternatives,
Open Questions), and has a status of `Accepted` in its header. No phase 0–14 task is started until
the RFC for *that phase* is accepted (per the just-in-time schedule above — later RFCs may still be
unwritten while earlier phases are being implemented).

---

- [x] **Establish `docs/rfcs/` directory and RFC template**
  - *What:* Create `docs/rfcs/` and write `docs/rfcs/0000-template.md` with required sections:
    `Status`, `Motivation`, `Design`, `Alternatives Considered`, `Open Questions`, `Acceptance Criteria`.
  - *Output:* `docs/rfcs/0000-template.md` exists and is committed.
  - *Test/Validate:* `ls docs/rfcs/0000-template.md` exits 0. Template contains all six required
    section headings.

- [x] **Spike: end-to-end knowledge-recovery prototype (throwaway, do this FIRST)**
  - *What:* The riskiest hypothesis in the whole project is Phase 6 ("an LLM can reliably recover
    business meaning from SQL/Git"), yet it isn't tested until five phases of infrastructure are
    built. De-risk it now: a 1–2 day throwaway script (any language) that reads
    `tests/fixtures/ecommerce.sql`, calls Claude, and prints extracted entities + relationships +
    evidence fragments as JSON. No compiler infra, no crates.
  - *Output:* `docs/spikes/recovery-spike.md` — results write-up with sample output, prompt used,
    observed failure modes. The script itself may be discarded.
  - *Test/Validate:* Spike correctly identifies ≥ 80% of the entities and FK relationships in the
    fixture. Findings feed directly into RFC 0003 (KIR shape) and RFC 0008 (LLM policy). If the
    spike fails badly, the roadmap is rethought before any Rust is written — that is the point.

- [x] **RFC 0001 — Compiler Core architecture**
  - *What:* Define the `Compiler` lifecycle, the `CompilerPass` trait interface, how `PassManager`
    orders passes, what `Scheduler` controls, and the top-level data flow from CLI invocation through
    pass execution to output artifact. Specify error propagation and cancellation semantics. Must
    also decide the concurrency model up front: sync or async (tokio) end-to-end — `Observer::scan`
    (Phase 3), `LlmProvider::complete` (Phase 6), and parallel scheduling (Phase 13) must all share
    one model, because retrofitting async through a trait hierarchy later means rewriting every trait.
  - *Output:* `docs/rfcs/0001-compiler-core.md` with status `Accepted`.
  - *Test/Validate:* RFC answers: What is the signature of `CompilerPass::run()`? How are pass
    dependencies declared? What happens when a pass fails — do subsequent passes still run? Is the
    pipeline sync or async, and if async, is tokio adopted from Phase 0?

- [x] **RFC 0002 — Artifact system and content-addressing scheme**
  - *What:* Define the artifact type hierarchy, the fields every artifact must carry (id, checksum
    algorithm, metadata shape, dependency list, version), the on-disk storage layout under `.ekos/`,
    the cache-hit / cache-miss decision algorithm, and serialization format (JSON v1).
  - *Output:* `docs/rfcs/0002-artifact-system.md` with status `Accepted`.
  - *Test/Validate:* RFC answers: What hashing algorithm for content-addressing? What is the on-disk
    path formula for a given artifact id? How are artifact dependencies expressed?

- [x] **RFC 0003 — Knowledge Intermediate Representation (KIR)**
  - *What:* Define the four KIR node types (`KirObject`, `KirRelationship`, `KirEvent`,
    `KirEvidence`), their mandatory and optional fields, how ids are assigned, how Evidence links to
    its source artifact, and the JSON schema for serialized KIR. Must define a **single evidence
    model** used across the whole system: `KirEvidence` is the one canonical type; Phase 2's
    `EvidenceArtifact` is its storage wrapper and Phase 8's `EvidenceRecord` is a denormalized
    projection of it — three views of one type, never three independently evolving types.
  - *Output:* `docs/rfcs/0003-kir.md` with status `Accepted`.
  - *Test/Validate:* RFC includes a worked example: one SQL table → one `KirObject` with two
    `KirEvidence` nodes showing exact JSON shape.

- [x] **RFC 0004 — Semantic Knowledge Ledger** — **the one genuinely missing RFC document, found by
  the 2026-08-26 audit and written retroactively that same day** (`docs/rfcs/0004-semantic-
  knowledge-ledger.md`, not the `0004-ledger.md` filename originally sketched below — matches this
  directory's own real naming convention, e.g. `0001-compiler-core.md`). The ledger itself was
  real and built (this session worked with it extensively); only the design document was skipped
  at the time. Written to describe what was actually shipped, including one real, still-open gap
  it surfaced: `source_artifact_id`/full audit-trail provenance was never implemented (see the
  Phase 9 item below, corrected to reflect this).
  - *What:* Define the ledger's append-only guarantees, the entry format, indexing strategy for
    current-state and historical queries, and how the ledger enforces immutability at the API level.
    Must make two explicit decisions. (1) **Event-sourcing vs. snapshots:** `ekos.md` declares
    "events are the only mechanism that changes enterprise state" (state = a fold over events), but
    the Phase 9 tasks as written store full object snapshots — these imply different schemas; pick
    one and adjust Phase 9 accordingly. (2) **Storage engine:** SQLite is acceptable as an
    explicitly disposable v0.x backend, but it must live behind a `LedgerBackend` trait, and the RFC
    must document what SQLite does NOT solve — concurrent writers, unbounded append-only growth and
    compaction, and branch-by-file-copy — so the v1.0 backend swap is planned, not a rescue.
  - *Output:* `docs/rfcs/0004-ledger.md` with status `Accepted`.
  - *Test/Validate:* RFC answers: Can an entry ever be deleted? Snapshot or event-sourced — and how
    is current state reconstructed? What happens on a write failure mid-append? What is the
    migration path off SQLite when a single enterprise ledger exceeds ~10 GB or needs concurrent
    writers?

- [x] **RFC 0005 — Runtime and state reconstruction**
  - *What:* Define the Runtime's read-only API, how it reconstructs current and historical object
    state from ledger events, the `Neighborhood` concept (depth-bounded graph traversal), and the
    interface the AI layer will call.
  - *Output:* `docs/rfcs/0005-runtime.md` with status `Accepted`.
  - *Test/Validate:* RFC includes a worked example: ledger with three events on one Object → Runtime
    returns correct reconstructed state showing field-by-field evolution.

- [x] **RFC 0006 — Observation SDK and connector contract**
  - *What:* Define the `Observer` trait signature, `ScanContext` contents (config, logger, progress
    sink), `ObservationPackage` output structure, how connectors are discovered and loaded (static
    linking vs. dynamic plugins), and the versioning contract between SDK and plugins.
  - *Output:* `docs/rfcs/0006-observation-sdk.md` with status `Accepted`.
  - *Test/Validate:* RFC answers: Can a connector be written in isolation without depending on
    `compiler-core`? What is the minimal `Cargo.toml` for a new connector crate?

- [x] **RFC 0007 — Identity Resolution algorithm**
  - *What:* Define the similarity scoring approach (name normalization, structural fingerprint,
    contextual embedding), the merge confidence threshold, how conflicts are surfaced, and the output
    format (canonical `KirObject` with provenance linking back to all merged sources).
  - *Output:* `docs/rfcs/0007-identity-resolution.md` with status `Accepted`.
  - *Test/Validate:* RFC includes a worked example: `Customer` (Postgres), `Buyer` (Confluence),
    `client` (Git commit message) → merged canonical Object with confidence score ≥ 0.85.

- [x] **RFC 0008 — LLM policy: determinism, caching, model pinning**
  - *What:* The coding rules require "every compiler pass deterministic", but Phase 6 passes call
    an LLM — inherently non-deterministic. This RFC resolves the contradiction: pin the model
    version, use temperature 0, cache every response keyed by content hash of (model, prompt,
    params), and treat a cached response as part of the build's input set. Re-running a build with
    a warm cache is then bit-for-bit reproducible; invalidating the cache is an explicit,
    audited action. Also define cost controls (token budgets per pass) and fallback behaviour when
    the LLM is unavailable (deterministic extraction still runs; LLM-derived knowledge is skipped
    with a diagnostic).
  - *Output:* `docs/rfcs/0008-llm-policy.md` with status `Accepted`.
  - *Test/Validate:* RFC answers: What exactly is hashed for the cache key? What happens to cached
    knowledge when the pinned model version is upgraded? How is LLM-derived knowledge distinguished
    from deterministically extracted knowledge in Evidence confidence scores?

---

## Phase 0 — Bootstrap

**Goal:** A Cargo workspace that compiles and tests cleanly on a fresh clone.

**Context:** Before any domain logic is written, the build toolchain, CI pipeline, and repository
skeleton must exist. This phase has zero business logic — its only job is proving that the development
environment is reproducible. Every subsequent phase depends on `cargo build --workspace` being green.

**Inputs:** None (greenfield).

**Outputs:** A Cargo workspace at `ekos/` with skeletal crates, a passing CI pipeline, a Docker dev
image, and a `ekos --help` CLI that runs without panicking.

**Validation:**
```bash
git clone <repo> && cd ekos
cargo build --workspace      # exits 0
cargo test --workspace       # exits 0
cargo clippy --workspace     # zero warnings
cargo fmt --check            # exits 0
ekos --help                  # prints usage, exits 0
```

---

- [x] **Initialise Cargo workspace (`ekos/Cargo.toml`)**
  - *What:* Create `ekos/Cargo.toml` as a `[workspace]` manifest listing all planned member crates:
    `crates/compiler-core`, `crates/compiler-sdk`, `crates/scheduler`, `crates/artifact`,
    `crates/observation-sdk`, `crates/cli`, `crates/common`. Set `resolver = "2"` and
    `edition = "2024"` in each member's `Cargo.toml`. Each member has an empty `src/lib.rs`
    (or `src/main.rs` for `cli`).
  - *Output:* `ekos/Cargo.toml` workspace manifest; `ekos/crates/*/Cargo.toml`; `ekos/crates/*/src/lib.rs`.
  - *Test/Validate:* `cargo build --workspace` from `ekos/` exits 0 with no source files beyond
    empty `lib.rs` stubs.

- [x] **Scaffold crate skeletons: `compiler-core`, `compiler-sdk`, `scheduler`, `artifact`, `observation-sdk`, `cli`, `common`**
  - *What:* For each crate, add a `[package]` section with correct name, version `0.1.0`, edition
    `2024`. Add inter-crate dependencies (e.g., `cli` depends on `compiler-core`). Ensure no circular
    dependencies exist. `cli` gets `src/main.rs` with `fn main() {}`.
  - *Output:* All crates compile individually (`cargo build -p <crate>`) and as a workspace.
  - *Test/Validate:* `for crate in compiler-core compiler-sdk scheduler artifact observation-sdk cli common; do cargo build -p $crate; done` — all exit 0.

- [x] **GitHub Actions CI: `cargo build`, `cargo test`, `cargo clippy`, `cargo fmt --check`**
  - *What:* Create `.github/workflows/ci.yml` with a single job that runs on `push` and
    `pull_request` to `main`. Steps: checkout → install stable Rust toolchain → `cargo build
    --workspace` → `cargo test --workspace` → `cargo clippy --workspace -- -D warnings` → `cargo fmt
    --check`.
  - *Output:* `.github/workflows/ci.yml`; a green CI run on the first push.
  - *Test/Validate:* Push a branch; GitHub Actions shows all steps green. Introduce a `clippy`
    warning intentionally; confirm CI fails on that step.

- [x] **Docker development image** — done (2026-08-26), the one genuinely missing item found by a
  direct spot-check audit of Phase -1 through Phase 13 (most items in that range were already
  implemented — real work, just never had their stale planning-template checkbox updated; see the
  "Phase -1 through 13 checkbox audit" entry below for the rest). `Dockerfile.dev` (repo root):
  `rust:1.93-slim` (the real version this workspace already builds with, `rustc --version` —
  matching the spec's `rust:1.XX-slim` template, not inventing a new toolchain-pinning policy; CI
  itself still floats on `stable`), `build-essential`/`pkg-config` (checked `ekos/Cargo.toml`
  directly first: only `zstd-sys`'s C build script needs a compiler — `rusqlite` uses its
  `bundled` feature, `reqwest` uses `rustls-tls`, no OpenSSL/protobuf anywhere), `rustfmt`+`clippy`
  components (matching `.github/workflows/ci.yml` exactly). `docker-compose.dev.yml`: mounts the
  repo, named volumes for `target/`/the cargo registry (a bind-mounted `target/` would otherwise
  mix container-built Linux/glibc artifacts with host-built ones). *Test/Validate*: live-verified
  for real — `docker compose -f docker-compose.dev.yml build` succeeds, then `docker compose -f
  docker-compose.dev.yml run --rm ekos cargo build -p ekos-kir` really compiles a real EKOS crate
  inside the container end to end (dependency resolution, a real C-backed crate build via
  `zstd-sys`, successful link) — not just "the image builds," the container's toolchain actually
  produces this workspace's real binaries.

- [x] **`ekos --help` produces output without panicking**
  - *What:* Wire up a minimal CLI in `crates/cli/src/main.rs` using `clap` (derive API). Define the
    top-level `ekos` command with `--version` and `--help`. No subcommands yet — just the skeleton.
  - *Output:* Binary `ekos` built by `cargo build -p cli`. Running `ekos --help` prints name,
    version, and usage line; exits 0.
  - *Test/Validate:* `cargo run -p cli -- --help` prints usage and exits 0. `cargo run -p cli --
    --version` prints `ekos 0.1.0` and exits 0.

---

## Phase 1 — Compiler Core

**Goal:** Build the compiler's infrastructure skeleton — pass management, scheduling, diagnostics,
config, and logging — with no enterprise or AI logic.

**Context:** This phase is to EKOS what LLVM's `PassManager` is to a C++ compiler: the machinery
that orchestrates compilation without knowing anything about what is being compiled. Getting this right
before writing any passes is critical because every future phase plugs into these abstractions.
Correctness here means deterministic, testable, dependency-ordered pass execution with rich diagnostics.

**Inputs:** Phase 0 workspace skeleton; RFC 0001 (Compiler Core architecture).

**Outputs:** `compiler-core` crate with public traits and structs for `Compiler`, `PassManager`,
`Scheduler`, `Diagnostics`, `Configuration`, `Logging`; CLI subcommands `init`, `build`, `clean`,
`doctor`.

**Validation:**
```bash
cargo test -p compiler-core         # all unit tests pass
cargo run -p cli -- init            # creates .ekos/ directory
cargo run -p cli -- doctor          # prints environment check, exits 0
cargo run -p cli -- build           # runs zero passes, prints "Build complete", exits 0
```

---

- [x] **`compiler-core`: `Compiler` struct and lifecycle**
  - *What:* Define `pub struct Compiler` in `crates/compiler-core/src/lib.rs`. It holds a
    `PassManager`, a `Configuration`, and a `DiagnosticSink`. Implement `Compiler::new(config) ->
    Self` and `Compiler::run() -> Result<(), CompilerError>` which delegates to `PassManager::run_all()`.
  - *Output:* `Compiler` struct with `new` and `run` methods; `CompilerError` enum.
  - *Test/Validate:* Unit test: `Compiler::new(default_config()).run()` with zero registered passes
    returns `Ok(())`. With a pass that returns `Err`, `run()` propagates the error.

- [x] **`compiler-core`: `PassManager` — registers and sequences compiler passes**
  - *What:* Define `pub trait CompilerPass` with `fn name(&self) -> &str`, `fn dependencies(&self)
    -> &[&str]`, and `fn run(&mut self, ctx: &mut PassContext) -> Result<(), PassError>`. Implement
    `PassManager` that holds `Vec<Box<dyn CompilerPass>>`, validates the dependency DAG (reject
    cycles), and returns an execution order via topological sort.
  - *Output:* `CompilerPass` trait; `PassManager::register()`, `PassManager::execution_order()`,
    `PassManager::run_all()`.
  - *Test/Validate:* Unit tests: (1) three passes A→B→C returns order [A, B, C]; (2) cycle A→B→A
    returns `Err(CycleDetected)`; (3) unknown dependency returns `Err(UnknownDependency)`.

- [x] **`compiler-core`: `Scheduler` — controls pass execution order and dependencies**
  - *What:* `Scheduler` wraps `PassManager` and adds execution policy: sequential (default),
    with hooks for future parallel execution. Exposes `Scheduler::execute(passes, ctx)` which runs
    passes in declared order, collecting all diagnostics rather than stopping at the first error
    (configurable via `FailureMode::FailFast | FailureMode::Collect`).
  - *Output:* `Scheduler` struct; `FailureMode` enum; `ExecutionReport` containing pass outcomes.
  - *Test/Validate:* Unit test: two passes where the second fails — in `Collect` mode both run and
    `ExecutionReport` contains two entries; in `FailFast` mode the second pass does not run.

- [x] **`compiler-core`: `Diagnostics` — structured error and warning reporting**
  - *What:* Define `Diagnostic { severity: Severity, code: &str, message: String, location: Option<SourceLocation> }` and `DiagnosticSink` (collects diagnostics during a build). `Severity` = `Error | Warning | Info`. Implement `DiagnosticSink::emit()`, `::errors()`, `::has_errors()`.
  - *Output:* `Diagnostic`, `DiagnosticSink`, `Severity`, `SourceLocation` types in `compiler-core`.
  - *Test/Validate:* Unit test: emit two warnings and one error; assert `has_errors()` = true;
    assert `errors().len()` = 1; assert total `diagnostics().len()` = 3.

- [x] **`compiler-core`: `Configuration` — typed config loading**
  - *What:* Define `EkosConfig` struct with fields for workspace root, artifact cache directory,
    log level, and enabled connectors. Implement loading from `ekos.toml` at the workspace root using
    `toml` crate. Provide `EkosConfig::default()` and `EkosConfig::from_file(path) -> Result<Self>`.
  - *Output:* `EkosConfig` struct; `ekos.toml` example file at repo root; config loading and
    validation logic.
  - *Test/Validate:* Unit test: parse a fixture `ekos.toml` string; assert field values match.
    Pass a malformed TOML; assert `from_file` returns `Err`.

- [x] **`compiler-core`: `Logging` — structured, levelled, per-crate**
  - *What:* Initialise `tracing` / `tracing-subscriber` in `compiler-core`. Configure log level from
    `EkosConfig`. Each crate uses `tracing::instrument` on its public entry points. Log format:
    structured JSON in CI/production, human-readable in development (controlled by `EKOS_LOG_FORMAT`
    env var).
  - *Output:* `init_logging(config: &EkosConfig)` function in `compiler-core`; `tracing` calls in
    all public functions.
  - *Test/Validate:* `EKOS_LOG=debug cargo run -p cli -- doctor 2>&1 | grep '"level":"DEBUG"'`
    finds at least one structured log line.

- [x] **`cli`: `ekos init`**
  - *What:* Subcommand that creates a `.ekos/` directory at the current workspace root containing:
    `config/` (empty), `artifacts/` (empty), `ledger/` (empty). Writes a default `ekos.toml` if none
    exists. Idempotent — safe to run twice.
  - *Output:* `.ekos/` directory tree on disk; default `ekos.toml`.
  - *Test/Validate:* Run `ekos init` in an empty directory; assert `.ekos/artifacts/`, `.ekos/ledger/`
    exist. Run again; assert no error and no duplicate files.

- [x] **`cli`: `ekos build`**
  - *What:* Subcommand that loads `ekos.toml`, constructs a `Compiler`, registers configured passes
    (none yet), runs the compiler, and prints a summary of the `ExecutionReport`. Exit code 0 on
    success, non-zero if any `Error`-severity diagnostic was emitted.
  - *Output:* Running `ekos build` prints `Build complete. 0 passes run, 0 errors.` and exits 0.
  - *Test/Validate:* `cargo run -p cli -- build` exits 0 and prints the summary line. Inject a
    failing pass via test harness; assert non-zero exit and error message on stderr.

- [x] **`cli`: `ekos clean`**
  - *What:* Subcommand that deletes `.ekos/artifacts/` contents (cached artifacts) but preserves
    `.ekos/ledger/` and `ekos.toml`. Prints count of deleted files.
  - *Output:* Artifact cache cleared; ledger untouched.
  - *Test/Validate:* Create dummy files in `.ekos/artifacts/`; run `ekos clean`; assert artifact
    files gone. Assert `.ekos/ledger/` still exists.

- [x] **`cli`: `ekos doctor`**
  - *What:* Subcommand that checks the environment and prints a status report: Rust version, workspace
    root location, `ekos.toml` validity, `.ekos/` directory presence, writability of artifact cache.
    Each check prints `[OK]` or `[FAIL]` with a description.
  - *Output:* Human-readable diagnostic report on stdout; exits 0 if all checks pass, 1 if any fail.
  - *Test/Validate:* `ekos doctor` in a properly initialised workspace prints all `[OK]` and exits 0.
    Remove `ekos.toml`; assert `ekos doctor` prints `[FAIL]` for config check and exits 1.

---

## Phase 1.5 — Walking Skeleton (vertical slice)

**Goal:** One thin end-to-end path — observe a directory, produce minimal knowledge, store it,
query it back — before any single layer is widened.

**Context:** Without this phase, nothing user-visible exists until Phase 11 (`ekos ask`) — a pure
waterfall where integration risk accumulates silently for months. The skeleton exercises every
interface boundary (observer → artifact → KIR → ledger → query) while each piece is still small
enough to change cheaply; interface mistakes surface in days, not phases. Quality bar: real crates,
real tests, minimal scope. Each piece here is deliberately a stub that a later phase replaces or
widens — that is by design, not technical debt. No LLM, no identity resolution, no CKM, no SDK.

**Inputs:** Phase 1 compiler core (Compiler, PassManager, CLI skeleton).

**Outputs:** `ekos init && ekos build && ekos query object <id>` works end-to-end against a
directory of files, with evidence attached to every stored object.

**Validation:**
```bash
ekos init
ekos build          # observes fixture dir, writes minimal KIR to the skeleton ledger
ekos query object <id-printed-by-build>   # returns JSON with name + evidence
cargo test --test skeleton                # end-to-end test passes in CI
```

---

- [x] **Minimal file observer (inline, pre-SDK)**
  - *What:* A hard-coded pass inside `compiler-core` (no `Observer` trait yet) that walks a
    configured directory and emits one observation per file (path, size, sha256). Replaced by the
    real SDK-based connectors in Phases 3–4.
  - *Output:* `ekos build` prints "N files observed" for the fixture directory.
  - *Test/Validate:* Run against `tests/fixtures/sample_project/`; assert observation count equals
    the known fixture file count.

- [x] **Minimal KIR subset (`KirObject` + `KirEvidence` only)**
  - *What:* Just two of the four node types, with only mandatory fields, defined in `crates/kir`.
    Each observed file becomes a `KirObject(kind=File)` with one `KirEvidence` pointing at the file
    path. Extended to the full four-type model in Phase 5 (the crate and ids carry forward).
  - *Output:* `KirObject` and `KirEvidence` structs in `crates/kir`; build produces one object per file.
  - *Test/Validate:* Unit test: object → JSON → object round-trip. Build output artifact contains
    one object per fixture file, each with exactly one evidence node.

- [x] **Minimal ledger append + read-by-id**
  - *What:* A single SQLite table (`entries`) with `append(entry)` and `get(id)` — no indexes, no
    history, no integrity checking. `ekos build` writes each `KirObject` straight to it. Replaced by
    the full ledger in Phase 9 (same crate, same `LedgerBackend` trait shape).
  - *Output:* `crates/ledger` with the two-function skeleton API; `.ekos/ledger/ledger.db` populated
    by `ekos build`.
  - *Test/Validate:* Unit test: append then get returns the identical entry. After `ekos build`,
    row count in SQLite equals fixture file count.

- [x] **Minimal `ekos query object <id>`**
  - *What:* CLI subcommand that calls `ledger.get(id)` and prints the object as JSON, including its
    evidence. Widened into the full Runtime-backed query in Phase 10.
  - *Output:* `ekos query object <id>` subcommand.
  - *Test/Validate:* Query an id printed by `ekos build`; assert JSON output contains the file path
    in both `name` and the evidence fragment. Unknown id prints "Not found", exits 1.

- [x] **End-to-end skeleton test in CI**
  - *What:* One integration test (`tests/skeleton.rs`) that runs init → build → query
    programmatically against `tests/fixtures/sample_project/` and asserts the full loop. This test
    stays green through Phases 2–10 as each stub is swapped for its real implementation — it is the
    canary proving the pipeline never breaks while layers are widened.
  - *Output:* `cargo test --test skeleton` passes; wired into CI.
  - *Test/Validate:* CI runs the skeleton test on every PR. Deliberately break the ledger append;
    assert the skeleton test fails.

---

## Phase 2 — Artifact System

**Goal:** Make every compiler input and output a typed, content-addressable, cacheable artifact.

**Context:** Artifacts are the currency of the EKOS compiler — they flow between passes the same way
object files flow between compiler stages in a traditional build system. By making all data
content-addressable from the start, the compiler gains caching, reproducibility, and dependency
tracking for free. This phase has no business logic; it is pure infrastructure.

**Inputs:** Phase 1 `compiler-core` (PassContext, DiagnosticSink); RFC 0002 (artifact system).

**Outputs:** `artifact` crate with five artifact types, a content-addressable store, and serialization.
`compiler-core` updated to read/write/cache artifacts through a unified API.

**Validation:**
```bash
cargo test -p artifact              # all tests pass
cargo test -p compiler-core        # cache-hit tests pass
# Manual: write an artifact, read it back, mutate its content, verify checksum mismatch is detected
```

---

- [x] **`artifact`: `ObservationArtifact`**
  - *What:* `pub struct ObservationArtifact` containing: `id: ArtifactId`, `checksum: Checksum`,
    `metadata: ArtifactMeta`, `dependencies: Vec<ArtifactId>`, `version: u32`, `source: SourceRef`
    (connector name + target), `raw_data: serde_json::Value`. `ArtifactId` is a `[u8; 32]` SHA-256
    hash of content.
  - *Output:* `ObservationArtifact` type in `crates/artifact/src/observation.rs`; serializes/deserializes to JSON.
  - *Test/Validate:* Unit test: construct an `ObservationArtifact`, serialize to JSON, deserialize
    back, assert round-trip equality. Assert two artifacts with identical content produce identical ids.

- [x] **`artifact`: `KnowledgeArtifact`**
  - *What:* `pub struct KnowledgeArtifact` holding compiled KIR output: `id`, `checksum`, `metadata`,
    `dependencies: Vec<ArtifactId>` (points to source `ObservationArtifact`s), `version`, `kir:
    Vec<KirNode>` (placeholder type until Phase 5).
  - *Output:* `KnowledgeArtifact` type in `crates/artifact/src/knowledge.rs`; JSON serializable.
  - *Test/Validate:* Unit test: round-trip serialization. Assert `dependencies` field is preserved.

- [x] **`artifact`: `EvidenceArtifact`**
  - *What:* `pub struct EvidenceArtifact` holding provenance records: `id`, `checksum`, `metadata`,
    `source_artifact_id: ArtifactId`, `location: SourceLocation` (file, line, column), `fragment: String`
    (the raw text snippet that was the evidence). Links a knowledge claim to its source.
  - *Output:* `EvidenceArtifact` type in `crates/artifact/src/evidence.rs`; JSON serializable.
  - *Test/Validate:* Unit test: construct with a SQL snippet as fragment; serialize and deserialize;
    assert `fragment` and `location` are preserved exactly.

- [x] **`artifact`: `DiagnosticArtifact`**
  - *What:* `pub struct DiagnosticArtifact` collecting compiler diagnostics for a build run: `id`,
    `checksum`, `metadata`, `diagnostics: Vec<Diagnostic>` (from `compiler-core`). Allows storing
    and diffing diagnostic output across builds.
  - *Output:* `DiagnosticArtifact` type in `crates/artifact/src/diagnostic.rs`; JSON serializable.
  - *Test/Validate:* Unit test: create with two warnings; serialize; deserialize; assert `diagnostics.len() == 2`.

- [x] **`artifact`: `IndexArtifact`**
  - *What:* `pub struct IndexArtifact` acting as a manifest for a build run: `id`, `checksum`,
    `metadata`, `entries: HashMap<String, ArtifactId>` (logical name → artifact id). Used by the
    compiler to locate artifacts by name without scanning the store.
  - *Output:* `IndexArtifact` type in `crates/artifact/src/index.rs`; JSON serializable.
  - *Test/Validate:* Unit test: insert three entries; serialize; deserialize; assert all three entries
    are present by key lookup.

- [x] **Each artifact carries: unique id, checksum, metadata, dependencies, version**
  - *What:* Extract shared fields into `pub struct ArtifactMeta { created_at: DateTime<Utc>,
    produced_by: String, schema_version: u32 }` and a blanket `Artifact` trait with `fn id()`,
    `fn checksum()`, `fn meta()`, `fn dependencies()`, `fn version()`. All five types implement this trait.
  - *Output:* `Artifact` trait in `crates/artifact/src/lib.rs`; `ArtifactMeta` struct; all types impl trait.
  - *Test/Validate:* Unit test using the trait object: `let a: &dyn Artifact = &obs_artifact; assert_eq!(a.version(), 1)`.

- [x] **`compiler-core`: artifact read / write / cache / reuse API**
  - *What:* Add `ArtifactStore` to `compiler-core` with: `fn write<A: Artifact>(&self, artifact: A)
    -> Result<ArtifactId>`, `fn read<A: Artifact>(&self, id: &ArtifactId) -> Result<A>`, `fn
    exists(&self, id: &ArtifactId) -> bool`. `PassContext` gains an `artifact_store: &ArtifactStore`
    field so passes can read inputs and write outputs.
  - *Output:* `ArtifactStore` trait and filesystem implementation in `compiler-core`.
  - *Test/Validate:* Unit test: write an `ObservationArtifact`, read it back by id, assert equality.
    Call `exists()` for a known id (true) and an unknown id (false).

- [x] **Content-addressable artifact store (local filesystem backend)**
  - *What:* Implement `FileSystemArtifactStore` that stores artifacts at
    `.ekos/artifacts/<first-2-hex-bytes>/<full-id>.json` (Git object store layout). The id is the
    SHA-256 of the canonically serialized content **excluding volatile metadata** (`created_at` and
    similar wall-clock fields) — otherwise identical content hashed at different times yields
    different ids and the cache never hits. On write, compute hash, check if file already exists
    (cache hit), skip write if so.
  - *Output:* `FileSystemArtifactStore` in `compiler-core/src/store.rs`. On-disk files appear at
    the expected paths.
  - *Test/Validate:* Write the same artifact twice; assert only one file is written (check `mtime`
    or file count). Write two artifacts with different content; assert two different files exist.
    Construct the same logical artifact at two different wall-clock times; assert identical ids.

- [x] **Serialization for all artifact types (JSON initially)**
  - *What:* Derive `serde::Serialize` + `serde::Deserialize` on all artifact types and their
    constituent types. Add a `schema_version: u32` field to `ArtifactMeta` (currently `1`). Ensure
    all `DateTime` fields serialize as ISO-8601 strings.
  - *Output:* All five artifact types round-trip through `serde_json::to_string` / `from_str` without data loss.
  - *Test/Validate:* Property-based test (using `proptest` or hand-written): for each artifact type,
    construct with arbitrary field values, serialize, deserialize, assert structural equality.

---

## Phase 3 — Observation SDK

**Goal:** Define the public contract that all connectors must implement, and ship two reference connectors.

**Context:** The Observation SDK is EKOS's plugin boundary. It must be stable before any real connectors
are written, because changing the `Observer` trait later would break all existing connectors. The SDK
crate must have zero dependency on `compiler-core` internals — a connector author should be able to
implement `Observer` by depending only on `observation-sdk`. The two reference connectors (File, Git)
serve as the SDK's acceptance test and as copy-paste starting points.

**Inputs:** Phase 2 artifact system (specifically `ObservationArtifact`); RFC 0006 (Observation SDK contract).

**Outputs:** `observation-sdk` crate with `Observer` trait, `ScanContext`, `ObservationPackage`;
two working connectors in `plugins/file/` and `plugins/git/`; integration guide in `docs/`.

**Validation:**
```bash
cargo test -p observation-sdk
cargo test -p plugin-file
cargo test -p plugin-git
# Run file observer against the repo itself; assert ObservationPackage is written to disk
cargo run -p cli -- build   # should discover and run the file observer if configured
```

---

- [x] **`observation-sdk`: `Observer` trait (`fn scan(...) -> ObservationArtifact`)**
  - *What:* Define `pub trait Observer: Send + Sync { fn name(&self) -> &str; fn scan(&self, ctx:
    &ScanContext) -> Result<ObservationPackage, ObserverError>; }`. `ObserverError` is a structured
    error type (not `Box<dyn Error>`). The trait must be object-safe so connectors can be boxed.
  - *Output:* `Observer` trait in `crates/observation-sdk/src/lib.rs`.
  - *Test/Validate:* Write a `NoopObserver` that implements the trait and returns an empty package;
    box it as `Box<dyn Observer>`; call `scan()`; assert `Ok(empty_package)`.

- [x] **`observation-sdk`: `ScanContext` — passes config and logging into connectors**
  - *What:* `pub struct ScanContext { pub config: ConnectorConfig, pub logger: tracing::Span, pub
    artifact_store: Arc<dyn ArtifactStore>, pub workspace_root: PathBuf }`. `ConnectorConfig` is a
    `HashMap<String, serde_json::Value>` allowing arbitrary connector-specific settings loaded from
    `ekos.toml`. Connectors must not access global state — everything they need comes via `ScanContext`.
  - *Output:* `ScanContext` and `ConnectorConfig` structs in `observation-sdk`.
  - *Test/Validate:* Unit test: build a `ScanContext` with a mock config map; pass to `NoopObserver`;
    assert the connector reads a config value via `ctx.config.get("key")`.

- [x] **`observation-sdk`: `ObservationPackage` — output format**
  - *What:* `pub struct ObservationPackage { pub observer: String, pub target: String, pub artifacts:
    Vec<ObservationArtifact>, pub metadata: PackageMeta }` where `PackageMeta` includes `scanned_at:
    DateTime<Utc>`, `duration_ms: u64`, `item_count: usize`. The package is itself serializable to
    a directory: `snapshot/<observer-name>/package.json` + individual artifact JSON files.
  - *Output:* `ObservationPackage` type; `fn write_to_dir(&self, dir: &Path) -> Result<()>` method.
  - *Test/Validate:* Unit test: write a package with two artifacts to a temp dir; assert
    `snapshot/<name>/package.json` exists and `artifact_count` in JSON matches 2.

- [x] **Example connector: File Observer (reference implementation)**
  - *What:* Create `plugins/file/` crate depending only on `observation-sdk`. Implement `Observer`
    to walk a directory tree from `ctx.workspace_root`, emit one `ObservationArtifact` per file with
    fields: `path`, `size_bytes`, `sha256`, `modified_at`. Respects a `ignore_patterns` config field
    (gitignore-style).
  - *Output:* `plugins/file/src/lib.rs`; passes `cargo test -p plugin-file`.
  - *Test/Validate:* Integration test: run the File Observer against `tests/fixtures/sample_project/`;
    assert the returned package contains exactly the expected number of file artifacts, each with
    correct path and non-zero size.

- [x] **Example connector: Git Observer (basic)**
  - *What:* Create `plugins/git/` crate using `git2` crate. Implement `Observer` to walk the commit
    history of a repo at `ctx.workspace_root`, emitting one `ObservationArtifact` per commit with
    fields: `sha`, `author`, `timestamp`, `message`, `changed_files: Vec<String>`.
  - *Output:* `plugins/git/src/lib.rs`; passes `cargo test -p plugin-git`.
  - *Test/Validate:* Integration test: point the Git Observer at the EKOS repo itself (has at least
    one commit); assert the returned package contains at least one commit artifact with a non-empty
    `sha` and `author`.

- [~] **SDK documentation and integration guide** — **real, partial gap confirmed by the 2026-08-26
  Phase -1 through 13 audit**: `observation-sdk`'s public types (`Observer`, `ScanContext`,
  `ObservationPackage`) all carry real rustdoc (checked directly — the `Observer` trait's own
  contract doc comment is substantive, not a stub), and ~10 real, working connector crates under
  `plugins/` already serve as concrete, battle-tested reference implementations (`file`, `git`,
  `github`, `confluence`, `localdocs`, `pentaho`, `crypto`, `python`, `rust`, plus five
  scaffolded-only ones). What's genuinely still missing: a standalone `docs/connector-guide.md`
  walking a new connector author through the five steps this item named — never written. A real,
  well-scoped, low-risk documentation task for whoever picks it up next, not a design gap.
  - *What:* Write `docs/connector-guide.md` explaining: (1) how to create a new connector crate,
    (2) the minimal `Cargo.toml`, (3) how to implement `Observer`, (4) how to register it in
    `ekos.toml`, (5) how to test it. Include a complete minimal example (copy of `NoopObserver`).
  - *Output:* `docs/connector-guide.md`; all public types in `observation-sdk` have rustdoc.
  - *Test/Validate:* A developer following the guide from scratch can produce a working connector
    without reading any `compiler-core` source. `cargo doc -p observation-sdk --open` shows complete
    API documentation.

---

## Phase 4 — Observation Compiler

**Goal:** Ship production-grade connectors for Git, filesystem, PostgreSQL, and SQL Server.

**Context:** This is the first phase where EKOS touches real enterprise systems. The connectors must
be robust (retry logic, partial failure handling), faithful (they record facts, never interpret them),
and produce `ObservationPackage`s that are rich enough for the Knowledge Recovery passes in Phase 6.
The output of this phase — a `snapshot/` directory — is the input to all downstream compilation phases.

**Inputs:** Phase 3 Observation SDK; real or dockerized PostgreSQL / SQL Server / Git instances for
integration tests.

**Outputs:** Four production connector plugins; `snapshot/` directory written to disk by `ekos build`.

**Validation:**
```bash
# Start fixture databases via docker-compose
docker compose -f tests/docker-compose.yml up -d
cargo test -p plugin-postgres --features integration
cargo test -p plugin-sqlserver --features integration
cargo run -p cli -- build   # writes snapshot/ directory
ls snapshot/git/ snapshot/database/ snapshot/files/ snapshot/metadata.json
```

---

- [x] **Plugin: `git` — commits, branches, authors, diffs**
  - *What:* Extend the Phase 3 basic Git Observer into a full plugin. Emit separate artifact types
    for: `CommitArtifact` (sha, author, date, message, stats), `BranchArtifact` (name, tip sha,
    upstream), `DiffArtifact` (changed files, hunks, line counts per commit). Handle repos with
    10k+ commits by streaming rather than loading all history into memory.
  - *Output:* `plugins/git/` crate with full implementation; artifacts cover commits, branches, diffs.
  - *Test/Validate:* Integration test against the EKOS repo: assert commit count > 0, at least one
    branch artifact, diff artifacts contain file paths matching known changed files.

- [x] **Plugin: `filesystem` — directory trees, file metadata**
  - *What:* Extend Phase 3 File Observer. Emit: `FileArtifact` (path, size, sha256, mime_type,
    modified_at), `DirectoryArtifact` (path, child count, total size). Respect `.gitignore` and
    a configurable `exclude_patterns` list. Handle symlinks safely (record target, do not follow).
  - *Output:* `plugins/filesystem/` (or extend `plugins/file/`); directory tree faithfully captured.
  - *Test/Validate:* Run against `tests/fixtures/sample_project/` (checked-in fixture with known
    structure); assert exact file count, total size, and presence of specific file paths in output.

- [x] **Plugin: `postgres` — schemas, tables, columns, constraints, views, functions** —
  **superseded by a different, real, shipped architecture (2026-08-26 audit)**: not a live-database
  connector using `sqlx`/`tokio-postgres` as originally planned — instead, `sql_analyzer.rs` +
  `plugins/sql-dialect-postgres` (RFC 0031's dialect-parser design) parses real Postgres DDL/DML
  text directly (schemas, tables, columns, constraints, views — the same artifact surface this item
  wanted), without needing a live database connection or credentials. A deliberate, real design
  divergence from the original plan, not an unbuilt gap — DDL-file analysis needs no running
  database, matches how every other SQL dialect in this project is handled uniformly, and is what
  the real committed fixtures (`ecommerce.sql`, `northwind.sql`) actually exercise today.
  - *What:* Create `plugins/postgres/` using `sqlx` or `tokio-postgres`. Query information schema
    and pg_catalog to emit: `TableArtifact` (name, schema, columns with types/nullability),
    `ConstraintArtifact` (PK, FK, UNIQUE, CHECK), `ViewArtifact` (name, definition SQL),
    `FunctionArtifact` (name, language, body). Handle multiple schemas.
  - *Output:* `plugins/postgres/` crate; integration test fixture database (Dockerfile).
  - *Test/Validate:* Integration test: start a Postgres container with `tests/fixtures/ecommerce.sql`
    loaded; run connector; assert `orders` table artifact exists with correct column names and types;
    assert FK constraint artifact links `orders.customer_id` to `customers.id`.

- [x] **Plugin: `sqlserver` — same as postgres surface** — **same supersession as `postgres` above**:
  `plugins/sql-dialect-mssql` + `sql_analyzer.rs` covers this via DDL-text parsing, not a live
  `tiberius` connection.
  - *What:* Create `plugins/sqlserver/` using `tiberius`. Emit the same artifact types as the
    Postgres plugin (TableArtifact, ConstraintArtifact, ViewArtifact, FunctionArtifact) but query
    SQL Server's `INFORMATION_SCHEMA` and `sys.*` catalogs. Handle both Windows and SQL auth.
  - *Output:* `plugins/sqlserver/` crate; SQL Server integration test fixture.
  - *Test/Validate:* Integration test with SQL Server Express container: same assertions as Postgres
    fixture — table, constraint, view, and function artifacts all present with correct fields.

- [x] **Output: structured `ObservationPackage` per source written to `snapshot/`**
  - *What:* Update `ekos build` to iterate configured connectors, run each via `Observer::scan()`,
    and write results to `snapshot/<connector-name>/` using `ObservationPackage::write_to_dir()`.
    Write `snapshot/metadata.json` with build timestamp, connector list, and total artifact counts.
  - *Output:* After `ekos build`, the `snapshot/` directory exists with one subdirectory per
    connector and a `metadata.json` at the root.
  - *Test/Validate:* `ekos build` with all four connectors configured; assert `snapshot/git/`,
    `snapshot/database/`, `snapshot/files/` all exist and each contains a `package.json`; assert
    `snapshot/metadata.json` lists all four connectors.

- [x] **`ekos build` drives observation and writes packages to disk**
  - *What:* Wire the `build` subcommand to: load `ekos.toml` connector list, instantiate each
    connector plugin, run them via `Scheduler` (sequentially for now), collect diagnostics, write
    `snapshot/`, print summary. Exit non-zero if any connector returns an error.
  - *Output:* `ekos build` is the single command that runs observation end-to-end.
  - *Test/Validate:* `ekos build --dry-run` (add dry-run flag) prints which connectors would run
    without actually connecting. Full run produces snapshot on disk as above.

---

## Phase 5 — Knowledge Intermediate Representation (KIR)

**Goal:** Define the canonical in-memory and on-disk representation that all compiler passes read and write.

**Context:** KIR is the assembly language of the EKOS compiler — the common format that observation
outputs are promoted into and that all knowledge passes consume and produce. Defining it before writing
any knowledge logic prevents the analysis passes from having conflicting internal representations.
KIR is intentionally minimal: it has exactly four node types and no semantic enrichment of its own.

**Inputs:** RFC 0003 (KIR specification); Phase 2 artifact system (KIR is stored as `KnowledgeArtifact`).

**Outputs:** dedicated `crates/kir` crate with four node types, serialization, and a `KirGraph`
container; no optimization or semantic enrichment. KIR must be its own crate (not a `compiler-core`
module) because `identity` (Phase 7) must be usable standalone without pulling in `compiler-core`.

**Validation:**
```bash
cargo test -p kir
# Manually: serialize a KirGraph with all four node types to JSON, inspect the output
```

---

- [x] **`KirObject` — identity node**
  - *What:* `pub struct KirObject { id: KirId, name: String, kind: ObjectKind, properties:
    HashMap<String, serde_json::Value>, evidence: Vec<KirId> }`. `ObjectKind` is an open enum
    (e.g., `Table`, `Entity`, `Service`, `Api`, `Unknown`). `KirId` is a `Uuid` v4.
  - *Output:* `KirObject` type with serde derives.
  - *Test/Validate:* Unit test: construct a `KirObject` of kind `Table` named `"orders"`, serialize
    to JSON, deserialize, assert all fields are preserved.

- [x] **`KirRelationship` — semantic connection**
  - *What:* `pub struct KirRelationship { id: KirId, kind: RelationshipKind, from: KirId, to: KirId,
    properties: HashMap<String, serde_json::Value>, evidence: Vec<KirId> }`. `RelationshipKind`:
    `ForeignKey`, `Calls`, `Extends`, `DependsOn`, `OwnedBy`, `Unknown`.
  - *Output:* `KirRelationship` type with serde derives.
  - *Test/Validate:* Unit test: construct a `ForeignKey` relationship between two `KirObject` ids;
    serialize and deserialize; assert `from` and `to` ids match.

- [x] **`KirEvent` — immutable change record**
  - *What:* `pub struct KirEvent { id: KirId, kind: EventKind, subject: KirId, timestamp:
    DateTime<Utc>, payload: serde_json::Value, evidence: Vec<KirId> }`. `EventKind`: `Created`,
    `Modified`, `Deleted`, `Migrated`, `Deployed`.
  - *Output:* `KirEvent` type with serde derives.
  - *Test/Validate:* Unit test: construct a `Created` event for a `KirObject`, round-trip through JSON.

- [x] **`KirEvidence` — provenance record**
  - *What:* `pub struct KirEvidence { id: KirId, source_artifact: ArtifactId, location:
    SourceLocation, fragment: String, confidence: f32 }`. `confidence` is [0.0, 1.0]. This is the
    only node type that references a raw artifact — it is the bridge from compiled knowledge back to
    raw observations.
  - *Output:* `KirEvidence` type with serde derives.
  - *Test/Validate:* Unit test: construct evidence with `confidence = 0.95`, serialize, deserialize,
    assert `confidence` is preserved with < 0.001 float tolerance.

- [x] **KIR serialization (JSON)**
  - *What:* Define `pub struct KirGraph { objects: Vec<KirObject>, relationships: Vec<KirRelationship>,
    events: Vec<KirEvent>, evidence: Vec<KirEvidence> }` with a `fn to_json(&self) -> String` and
    `fn from_json(s: &str) -> Result<Self>`. Store `KirGraph` inside a `KnowledgeArtifact`.
  - *Output:* `KirGraph` type; round-trip serialization via `KnowledgeArtifact`.
  - *Test/Validate:* Integration test: write a `KirGraph` with one node of each type as a
    `KnowledgeArtifact`; read it back from the artifact store; assert structural equality.

- [x] **No optimization or semantic enrichment — pure structural representation**
  - *What:* Code review / architecture gate — not a code change. Ensure no business logic has leaked
    into the KIR types. `KirObject.name` is whatever string came from the source; no normalization,
    no synonym resolution, no confidence scoring on objects themselves (only on evidence).
  - *Output:* A checklist review confirming the KIR module has zero dependencies on the LLM layer or
    the identity resolver.
  - *Test/Validate:* `cargo tree -p kir` (or grep `Cargo.toml`) shows no dependency on any LLM
    client crate or the `identity` crate.

---

## Phase 6 — Knowledge Recovery

**Goal:** Extract business meaning from raw observations using compiler passes and LLM assistance.

**Context:** This is the first phase where EKOS produces semantic knowledge, not just structural data.
Each analyzer is a `CompilerPass` that receives an `ObservationArtifact` (or a full
`ObservationPackage`) and emits a `KnowledgeArtifact` containing `KirObject`s, `KirRelationship`s,
and `KirEvidence`s. Deterministic extraction (FK constraints, column names) runs first; the LLM is
invoked only for ambiguous or implicit relationships.

**Inputs:** Phase 5 KIR types; Phase 4 `ObservationPackage`s in `snapshot/`; LLM API key in env.

**Outputs:** `KnowledgeArtifact` files in `.ekos/artifacts/`; `ekos recover` command.

**Validation:**
```bash
ekos recover --source snapshot/database/  # runs SqlAnalyzer
# Inspect output artifact JSON: assert KirObjects for each table, KirRelationships for each FK
cargo test -p compiler-core -- knowledge_recovery   # unit tests with fixture SQL
```

---

- [x] **Compiler pass: `SqlAnalyzer` → Business Entities, Relationships, Evidence from SQL**
  - *What:* Implement `SqlAnalyzer: CompilerPass`. Input: `ObservationArtifact` from the Postgres or
    SQL Server connector. Deterministic extraction: every table → `KirObject(kind=Table)`, every FK
    constraint → `KirRelationship(kind=ForeignKey)`, every column → property on the object. LLM
    extraction: send table names + column names to the LLM with a prompt asking for likely business
    entity names and semantic relationships not expressed by FKs. Emit `KirEvidence` for each claim.
  - *Output:* `KnowledgeArtifact` with fully populated `KirGraph` stored in `.ekos/artifacts/`.
  - *Test/Validate:* Test with `tests/fixtures/ecommerce.sql`: assert `orders` table → `Order` object;
    assert `orders.customer_id` FK → `placed_by` relationship to `Customer`; assert each relationship
    has at least one `KirEvidence` node pointing back to the SQL artifact.

- [x] **Compiler pass: `GitAnalyzer` → change patterns, ownership, coupling**
  - *What:* Implement `GitAnalyzer: CompilerPass`. Input: `ObservationPackage` from the git connector.
    Extract: files that change together frequently → `KirRelationship(kind=CoupledWith)`, authors
    responsible for a path → `KirRelationship(kind=OwnedBy)`, modules that only one author touches
    → `KirObject` with `single_owner: true` property. LLM: interpret commit messages to tag commits
    with semantic labels (feature, bugfix, refactor, breaking-change).
  - *Output:* `KnowledgeArtifact` with ownership and coupling graph.
  - *Test/Validate:* Test against EKOS repo history: assert at least one `OwnedBy` relationship;
    assert commit artifacts are tagged with at least one semantic label.

- [x] **Compiler pass: `ConfluenceAnalyzer` → concepts and relationships from documentation**
  - *What:* Implement `ConfluenceAnalyzer: CompilerPass` (no Confluence connector yet — accept a
    directory of Markdown files as input for now). Parse Markdown, extract headings as candidate
    `KirObject`s, extract links between pages as `KirRelationship(kind=References)`. Use LLM to
    identify business concepts, definitions, and rules mentioned in the text. Emit `KirEvidence`
    citing the paragraph.
  - *Output:* `KnowledgeArtifact` from documentation.
  - *Test/Validate:* Test with `tests/fixtures/sample_docs/` (a few Markdown files). Assert headings
    become objects; assert cross-page links become relationships; assert at least one business rule
    is extracted as a `KirObject(kind=BusinessRule)`.

- [x] **LLM integration layer (provider-agnostic trait, first backend: Anthropic Claude)**
  - *What:* Define `pub trait LlmProvider: Send + Sync { async fn complete(&self, prompt: &str,
    max_tokens: u32) -> Result<String, LlmError>; }` in a new `crates/llm/` crate (or `common`).
    Implement `ClaudeProvider` using the Anthropic API (`claude-sonnet-4-6` model, streaming
    optional). Configuration via `ekos.toml` `[llm]` section: `provider = "claude"`, `api_key_env =
    "ANTHROPIC_API_KEY"`. Retry logic: 3 attempts with exponential backoff on rate-limit errors.
  - *Output:* `LlmProvider` trait; `ClaudeProvider` implementation; `ANTHROPIC_API_KEY` env var used.
  - *Test/Validate:* Unit test with a mock `LlmProvider`. Integration test (gated by
    `--features llm-integration`): send a real prompt to Claude; assert non-empty response string.

- [x] **LLM response cache (determinism + cost control, per RFC 0008)**
  - *What:* Implement `CachedLlmProvider` — a decorator around any `LlmProvider` that stores every
    response as an artifact keyed by SHA-256 of (model id, prompt, params). On cache hit, return
    the stored response without an API call. This is what makes LLM-based passes reproducible
    (warm cache ⇒ identical output) and makes re-runs free during development.
  - *Output:* `CachedLlmProvider` in the `llm` crate; cache artifacts under `.ekos/artifacts/llm/`.
  - *Test/Validate:* Unit test: two identical `complete()` calls hit the inner mock provider exactly
    once (call counter == 1). Changing one character of the prompt busts the cache (counter == 2).

- [x] **Recovery quality eval harness (golden dataset)**
  - *What:* Unit tests prove the code runs; they cannot tell whether the LLM extracted the *right*
    entities. Create `tests/eval/` with fixture inputs and hand-labelled expected KIR (golden
    files). An eval runner compares analyzer output against the labels and computes precision and
    recall for objects and relationships. This is the regression net for every future prompt change.
  - *Output:* `tests/eval/` golden dataset; an eval runner (`ekos eval` or a cargo test target)
    printing per-analyzer precision/recall.
  - *Test/Validate:* Eval on the ecommerce fixture reports ≥ 0.8 precision and recall for entities
    and FK relationships. Results are committed alongside prompt changes so quality drift is visible
    in review.

- [x] **`cli`: `ekos recover` command**
  - *What:* New subcommand that loads configured analyzers from `ekos.toml`, runs them via
    `PassManager` against the `snapshot/` directory produced by `ekos build`, and writes
    `KnowledgeArtifact`s to `.ekos/artifacts/`. Print a summary: passes run, objects discovered,
    relationships discovered, errors.
  - *Output:* `ekos recover` command; `KnowledgeArtifact` files on disk.
  - *Test/Validate:* `ekos build && ekos recover` on a repo with the Postgres fixture: assert
    `.ekos/artifacts/` contains at least one `KnowledgeArtifact`; print summary shows > 0 objects.

---

## Phase 7 — Identity Resolution

**Goal:** Merge synonymous concepts discovered across different sources into single canonical identities.

**Context:** After Phase 6, the knowledge graph contains multiple objects that refer to the same
real-world concept: `Customer` from the database, `Buyer` from Confluence, `client` from Git commit
messages. Without merging, every downstream query returns fragmented results. Identity Resolution is
architecturally separate from the compiler because it is a standalone capability that can be reused
by other systems.

**Inputs:** Phase 6 `KnowledgeArtifact`s containing raw (unresolved) `KirObject`s.

**Outputs:** Updated `KirGraph` where synonymous objects are merged into canonical objects with
provenance; `identity` crate usable as a standalone library.

**Validation:**
```bash
cargo test -p identity
ekos resolve   # new CLI command
# Inspect output: Customer/Buyer/client merged into one canonical object with confidence score
```

---

- [x] **`identity`: resolver trait and algorithm**
  - *What:* Define `pub trait IdentityResolver { fn resolve(&self, graph: &KirGraph) ->
    Result<ResolvedGraph, ResolverError>; }` where `ResolvedGraph` wraps `KirGraph` with an added
    `canonical_map: HashMap<KirId, KirId>` (original id → canonical id). Implement
    `DefaultIdentityResolver` orchestrating the scoring pipeline below.
  - *Output:* `identity` crate at `crates/identity/`; `IdentityResolver` trait.
  - *Test/Validate:* Unit test: pass a `KirGraph` with two identical objects (same name, same kind);
    assert `canonical_map` merges them into one.

- [x] **Similarity scoring (name-based, structural, contextual)**
  - *What:* Implement three scoring functions, each returning `f32` in [0, 1]:
    (1) `name_score`: Levenshtein distance + common synonyms (`customer`/`client`/`buyer`) from a
    configurable synonym map; (2) `structural_score`: overlap in property names and types between
    two `KirObject`s; (3) `contextual_score`: cosine similarity of LLM embeddings of the object's
    name + properties (optional, requires `llm` crate). Final score: weighted average. Add a
    candidate-blocking step before pairwise scoring: bucket objects by normalized-name prefix and
    kind, and only score within buckets — naïve all-pairs comparison is O(n²) and unusable beyond
    ~10k objects.
  - *Output:* Three scoring functions; configurable weights in `ekos.toml` `[identity]` section.
  - *Test/Validate:* Unit tests: `name_score("customer", "client") > 0.7`;
    `name_score("customer", "product") < 0.3`; `structural_score` higher for structurally similar objects.

- [x] **Canonical entity merging: `Customer` + `Buyer` + `Client` → one `KirObject`**
  - *What:* When score exceeds the configured merge threshold (default 0.8), merge the objects:
    canonical name = highest-evidence name, properties = union of all properties (conflicts flagged as
    diagnostics), evidence = union of all evidence from all merged objects. Emit `KirEvent(kind=Merged)`
    recording which ids were merged and the merge confidence.
  - *Output:* `merge(objects: &[&KirObject]) -> KirObject` function; merged object retains all evidence.
  - *Test/Validate:* Unit test: merge `Customer` (DB) and `Buyer` (Confluence); assert merged object
    has `evidence.len() == sum of both`; assert a `Merged` event was emitted; assert the original
    ids map to the canonical id in `canonical_map`.

- [x] **Confidence scoring on merges**
  - *What:* Each entry in `canonical_map` carries a `MergeRecord { canonical_id, source_ids, score:
    f32, merge_reason: String }`. `score` is the weighted similarity score that triggered the merge.
    Merges below threshold but above a `review_threshold` (default 0.6) are flagged as
    `Warning`-severity diagnostics requiring human review.
  - *Output:* `MergeRecord` type; diagnostic warnings for low-confidence merges.
  - *Test/Validate:* Unit test: merge two objects with score 0.65 (between thresholds); assert a
    `Warning` diagnostic is emitted with the object names and score in the message.

- [x] **Conflict detection and reporting**
  - *What:* When two objects being merged have the same property key with different types or
    semantically incompatible values (e.g., `id` is `INT` in DB but `UUID` in API), emit an
    `Error`-severity diagnostic listing the conflict. The merge still proceeds but marks the
    conflicting property as `conflict: true` in the canonical object's properties.
  - *Output:* Conflict diagnostics in `DiagnosticArtifact`; `conflict` flag on merged properties.
  - *Test/Validate:* Unit test: merge two objects where `id` has type `Int` vs `Uuid`; assert one
    `Error` diagnostic with both type names in the message; assert merged object has
    `properties["id"]["conflict"] == true`.

- [x] **Reusable as standalone library**
  - *What:* Ensure `crates/identity/` has zero dependency on `compiler-core` or `cli`. Its only
    dependencies are `crates/kir` (or the KIR module) and optionally `crates/llm`. Publish a
    `README.md` in the crate explaining standalone usage with a minimal code example.
  - *Output:* `crates/identity/README.md`; `cargo package -p identity` succeeds without errors.
  - *Test/Validate:* Write a standalone binary in `examples/identity_standalone.rs` that builds
    a small `KirGraph` and runs the resolver, with no `compiler-core` import. `cargo run --example
    identity_standalone` exits 0 and prints the resolution result.

- [x] **`cli`: `ekos resolve` command**
  - *What:* Subcommand that loads all `KnowledgeArtifact`s, runs the `IdentityResolver`, writes the
    `ResolvedGraph` as a new artifact, and prints a merge summary: merges made, low-confidence merges
    flagged for review, conflicts detected.
  - *Output:* `ekos resolve` subcommand (referenced by this phase's Validation section).
  - *Test/Validate:* After `ekos recover` on the ecommerce fixture, `ekos resolve` exits 0, the
    resolved-graph artifact exists in the store, and the summary reports merge counts.

---

## Phase 8 — Semantic Compiler

**Goal:** Transform resolved KIR into the Canonical Knowledge Model (CKM), the final output of compilation.

**Context:** The CKM is the stable, denormalized representation that downstream consumers (Ledger,
Runtime, AI) depend on. Unlike KIR (which is a mutable intermediate graph), the CKM is a verified,
deduplicated, cross-referenced model ready for permanent storage. This pass is the final compilation
step before the knowledge is committed to the ledger.

**Inputs:** Phase 7 `ResolvedGraph` (identity-resolved KIR); all `KnowledgeArtifact`s.

**Outputs:** CKM as a JSON document; `semantic` crate; CKM schema.

**Validation:**
```bash
cargo test -p semantic
ekos compile   # new CLI command: observation → recovery → identity → semantic → CKM output
cat .ekos/ckm/model.json | jq '.objects | length'   # > 0
```

---

- [x] **`semantic`: `SemanticCompiler` pass**
  - *What:* Implement `SemanticCompiler: CompilerPass`. Input: `ResolvedGraph` from Phase 7. Runs
    three sub-passes: (1) relationship normalisation, (2) cross-source evidence aggregation, (3) CKM
    schema validation. Emits a `KnowledgeArtifact` containing the CKM JSON.
  - *Output:* `SemanticCompiler` struct in `crates/semantic/src/lib.rs`.
  - *Test/Validate:* Unit test: pass a small `ResolvedGraph` with two objects and one relationship;
    assert `SemanticCompiler::run()` returns `Ok(())`; assert CKM artifact exists in store.

- [x] **Transform KIR → CKM (JSON, no binary)**
  - *What:* Define `CkModel { version: u32, compiled_at: DateTime<Utc>, objects: Vec<CkmObject>,
    relationships: Vec<CkmRelationship>, evidence_index: HashMap<KirId, EvidenceRecord> }`.
    `CkmObject` is a flattened, denormalized view of a canonical `KirObject` — no forward references,
    all related evidence embedded. Write to `.ekos/ckm/model.json`.
  - *Output:* `CkModel` type; `model.json` file on disk.
  - *Test/Validate:* `cat .ekos/ckm/model.json | python3 -m json.tool` exits 0 (valid JSON).
    Assert schema version field is `1`.

- [x] **Relationship normalisation and deduplication**
  - *What:* Within the `SemanticCompiler`, after identity resolution, the same relationship may be
    observed multiple times (FK in DB + reference in documentation). Deduplicate by `(from, to, kind)`
    tuple; merge evidence lists. Relationships pointing to non-existent objects are flagged as
    `Warning` diagnostics and dropped from the CKM.
  - *Output:* `normalize_relationships(graph: &ResolvedGraph) -> Vec<CkmRelationship>` function.
  - *Test/Validate:* Unit test: graph with three identical `ForeignKey` relationships; assert
    output contains exactly one with all three evidence entries merged.

- [x] **Cross-source evidence aggregation**
  - *What:* For each `CkmObject`, gather evidence from all source artifacts (DB connector, Git
    connector, Confluence analyzer) and embed as `evidence: Vec<EvidenceRecord>` sorted by confidence
    descending. Highest-confidence evidence fragment is used as the object's `primary_description`.
  - *Output:* `aggregate_evidence(object: &KirObject, artifacts: &ArtifactStore) -> Vec<EvidenceRecord>`
    function; each `CkmObject` has non-empty `evidence`.
  - *Test/Validate:* Unit test: object with evidence from two sources; assert aggregated evidence has
    both entries; assert highest-confidence evidence is `primary_description`.

- [x] **CKM schema definition and validation**
  - *What:* Write `docs/ckm-schema.json` as a JSON Schema document describing the CKM format.
    Implement `fn validate_ckm(model: &CkModel) -> Result<(), Vec<SchemaError>>` that checks:
    all relationship `from`/`to` ids exist as objects, all evidence `source_artifact` ids exist in
    store, no duplicate object ids.
  - *Output:* `docs/ckm-schema.json`; `validate_ckm` function; validation runs at end of `SemanticCompiler::run()`.
  - *Test/Validate:* Unit test: valid CKM passes validation. CKM with a dangling relationship
    (references non-existent object id) returns `Err` with the offending relationship id.

- [x] **`cli`: `ekos compile` command**
  - *What:* Subcommand that runs the full pipeline in order — observation (if snapshot is stale) →
    recovery → identity resolution → semantic compilation — and writes the CKM to
    `.ekos/ckm/model.json`. Prints a stage-by-stage summary. This is the one-command path from raw
    enterprise sources to a validated CKM.
  - *Output:* `ekos compile` subcommand (referenced by this phase's Validation section).
  - *Test/Validate:* `ekos compile` on the ecommerce fixture exits 0 and `.ekos/ckm/model.json`
    passes `validate_ckm`. Running it a second time with no source changes reuses cached stages.

---

## Phase 9 — Knowledge Ledger

**Goal:** Build the permanent, append-only store that is the single source of semantic truth.

**Context:** The ledger is where compiled knowledge lives permanently. Unlike the `.ekos/artifacts/`
cache (which is ephemeral and can be deleted with `ekos clean`), the ledger is never cleared. Every
write is timestamped and sourced. The ledger enables time-travel queries, full audit trails, and
reproducibility — given the same source systems at the same point in time, the same ledger state
must result. NOTE: the tasks below assume snapshot storage on SQLite — both are RFC 0004 decisions.
If the RFC picks event-sourcing or a different backend, adjust these tasks *before* starting the
phase, not during it.

**Inputs:** Phase 8 CKM output; RFC 0004 (ledger design).

**Outputs:** `ledger` crate; append-only store populated by `ekos commit`; `ekos ledger status` CLI.

**Validation:**
```bash
cargo test -p ledger
ekos commit    # new CLI: writes CKM to ledger
ekos ledger status   # prints entry count, last write time
# Attempt to overwrite a ledger entry directly (by editing the file); assert `ekos ledger verify` detects tampering
```

---

- [x] **`ledger`: append-only storage engine (behind `LedgerBackend` trait)**
  - *What:* Implement `Ledger` behind a `LedgerBackend` trait, with SQLite
    (`.ekos/ledger/ledger.db`) as the first — explicitly disposable — backend, per RFC 0004.
    One table: `entries(id TEXT PRIMARY KEY, type TEXT, payload BLOB, written_at INTEGER,
    source_artifact_id TEXT, checksum TEXT)`. Implement `fn append(&self, entry: LedgerEntry) ->
    Result<LedgerEntryId>` that inserts but never updates or deletes. `fn verify_integrity(&self) ->
    Result<(), Vec<IntegrityError>>` checks all checksums. No code outside the `ledger` crate may
    reference SQLite directly — everything goes through the trait, so the v1.0 backend swap touches
    one crate.
  - *Output:* `Ledger` struct in `crates/ledger/src/lib.rs`; SQLite schema.
  - *Test/Validate:* Unit test: `append` 3 entries; `verify_integrity()` returns `Ok(())`. Manually
    corrupt a checksum; assert `verify_integrity()` returns `Err` with the corrupted entry id.

- [x] **Store: Objects, Relationships, Events, Evidence**
  - *What:* Implement `LedgerWriter` with four typed methods: `write_object(obj: &CkmObject)`,
    `write_relationship(rel: &CkmRelationship)`, `write_event(evt: &KirEvent)`,
    `write_evidence(ev: &EvidenceRecord)`. Each serializes to JSON and calls `Ledger::append`. The
    ledger entry `type` field discriminates the four kinds.
  - *Output:* `LedgerWriter` in `crates/ledger/src/writer.rs`.
  - *Test/Validate:* Integration test: write one of each type; query the SQLite DB directly; assert
    four rows exist with correct `type` values.

- [x] **Current-state index**
  - *What:* Maintain a `current_state` table: `(object_id TEXT PRIMARY KEY, latest_entry_id TEXT)`.
    Updated atomically within the same SQLite transaction as the `entries` insert. Enables
    `LedgerReader::current_object(id) -> Option<CkmObject>` without scanning the full entry log.
  - *Output:* `current_state` table; `LedgerReader::current_object()` method.
  - *Test/Validate:* Write an object, then write an updated version with the same id; assert
    `current_object(id)` returns the second version; assert `entries` table has two rows for that id.

- [x] **Historical state index**
  - *What:* All `entries` rows are already the history. Implement `LedgerReader::object_history(id)
    -> Vec<(DateTime<Utc>, CkmObject)>` that returns all versions ordered by `written_at` ascending.
    For time-travel: `object_at(id, timestamp) -> Option<CkmObject>` returns the latest version
    with `written_at <= timestamp`.
  - *Output:* `LedgerReader::object_history()` and `object_at()` methods.
  - *Test/Validate:* Write object at t1, update at t2. Assert `object_at(id, t1)` returns v1,
    `object_at(id, t2)` returns v2, `object_at(id, t0)` returns `None`.

- [x] **Full audit trail (every write timestamped and sourced)** — **closed by RFC 0135 Part B /
  `devlog_160`.** `set_write_context` on the `KnowledgeStore` handle + `audit_trail(id)` on both
  backends + `ekos ledger audit` / `ekos_audit`. `commit`/`build` stamp `(run_id, stage,
  source_artifact_id)`. MVP is run+stage everywhere, artifact-level for `build`'s File objects;
  per-`KnowledgeArtifact` provenance through `compile` is the one remaining follow-up. Original
  gap writeup (still accurate context for the follow-up) below:

  **genuine, confirmed gap (2026-08-26
  audit, RFC 0004 written to close the missing-doc half of this finding)**: `written_at` is real
  (every `LedgerEntry` has it), but `source_artifact_id`/artifact-level provenance was never built —
  grepped `crates/ledger/src/*.rs` directly, no such field or method exists anywhere. What shipped
  instead, covering a related but distinct need: `KirEvidence` (RFC 0003) — every semantic
  conclusion cites a real `SourceLocation`/fragment, answering "why do we believe this" at the
  evidence level. Neither backend has ever needed "which pipeline run produced this write" for a
  real feature to date, which is likely why this was never revisited — but it's a real, scoped,
  buildable gap if a future need surfaces (`LedgerEntry` needs a new field, both backends need a
  migration path, every append call site needs a real `ArtifactId` threaded through — see RFC 0004
  for the full writeup).
  - *What:* Every `LedgerEntry` must include `source_artifact_id` (the `ArtifactId` of the
    `KnowledgeArtifact` that produced this knowledge). `written_at` uses wall-clock UTC time.
    Implement `LedgerReader::audit_trail(id) -> Vec<AuditRecord>` returning the full write history
    with artifact provenance.
  - *Output:* `AuditRecord { entry_id, written_at, source_artifact_id, type }`;
    `LedgerReader::audit_trail()`.
  - *Test/Validate:* Write an object twice from two different `KnowledgeArtifact` ids; assert
    `audit_trail()` returns two records with different `source_artifact_id` values.

- [x] **`cli`: `ekos commit` command (idempotent)**
  - *What:* Subcommand that reads the CKM at `.ekos/ckm/model.json` and writes objects,
    relationships, and evidence to the ledger via `LedgerWriter`. Must be idempotent: entry ids
    derive from content hashes and entries already present are skipped, so running `ekos commit`
    twice never duplicates knowledge in the append-only log.
  - *Output:* `ekos commit` subcommand (referenced by this phase's Validation section).
  - *Test/Validate:* Run `ekos commit` twice on the same CKM; assert the ledger entry count is
    identical after the second run and the summary prints "0 new entries".

- [x] **`cli`: `ekos ledger status`**
  - *What:* Subcommand that prints: total entry count, count per entry type, last write timestamp,
    integrity check result (`OK` / `TAMPERED`), and ledger file size.
  - *Output:* Human-readable status report on stdout; exits 0 if integrity check passes.
  - *Test/Validate:* After `ekos commit`, `ekos ledger status` prints non-zero counts for objects
    and relationships. `ekos ledger status` on an empty ledger prints zeros and exits 0.

---

## Phase 10 — Runtime

**Goal:** Build the read-only layer that reconstructs enterprise state from the ledger for query and display.

**Context:** The Runtime is the consumer-facing API of EKOS. AI agents, CLI users, and Knowledge
Services all go through the Runtime — never directly to the ledger. The Runtime's job is reconstruction,
not storage. It must be completely stateless with respect to writes: the Runtime has no `&mut self`
methods that affect the ledger.

**Inputs:** Phase 9 `Ledger`; RFC 0005 (Runtime design).

**Outputs:** `runtime` crate with `load_object`, `load_neighborhood`, `reconstruct_state`,
`reconstruct_state_at`; `ekos query` CLI.

**Validation:**
```bash
cargo test -p runtime
ekos query object <id>             # prints object as JSON
ekos query neighborhood <id> --depth 2   # prints graph
ekos query object <id> --at 2025-01-01  # historical reconstruction
```

---

- [x] **`runtime`: `load_object(id)`**
  - *What:* `fn load_object(&self, id: &KirId) -> Result<Option<CkmObject>, RuntimeError>` calls
    `LedgerReader::current_object(id)`. Returns `None` if the object has never been written to the
    ledger. Runtime is a thin read-only wrapper — no caching yet (Phase 13).
  - *Output:* `Runtime::load_object()` in `crates/runtime/src/lib.rs`.
  - *Test/Validate:* Integration test against a populated test ledger: `load_object(known_id)` returns
    `Some(obj)` with correct name. `load_object(unknown_id)` returns `None`.

- [x] **`runtime`: `load_neighborhood(id, depth)`**
  - *What:* `fn load_neighborhood(&self, id: &KirId, depth: u32) -> Result<KirGraph, RuntimeError>`
    performs a BFS from `id` up to `depth` hops, loading each related object via its relationships.
    Returns a `KirGraph` subgraph. Cycles are handled by tracking visited ids.
  - *Output:* `Runtime::load_neighborhood()`.
  - *Test/Validate:* Integration test: ledger with objects A→B→C (relationship chain). `load_neighborhood(A, 1)` returns A and B only. `load_neighborhood(A, 2)` returns A, B, and C.

- [x] **`runtime`: `reconstruct_state(id)` — current state**
  - *What:* `fn reconstruct_state(&self, id: &KirId) -> Result<ObjectState, RuntimeError>` builds
    an `ObjectState { object: CkmObject, relationships: Vec<CkmRelationship>, evidence: Vec<EvidenceRecord> }`
    by loading the object, all its relationships, and all associated evidence in one coherent view.
  - *Output:* `ObjectState` type; `Runtime::reconstruct_state()`.
  - *Test/Validate:* Integration test: ledger with an object, two relationships, and three evidence
    records. `reconstruct_state(id)` returns all five elements correctly linked.

- [x] **`runtime`: `reconstruct_state_at(id, timestamp)` — historical state**
  - *What:* `fn reconstruct_state_at(&self, id: &KirId, at: DateTime<Utc>) -> Result<Option<ObjectState>, RuntimeError>`
    calls `LedgerReader::object_at(id, at)` and reconstructs relationships and evidence that existed
    at that timestamp (using `written_at` filter on relationship entries).
  - *Output:* `Runtime::reconstruct_state_at()`.
  - *Test/Validate:* Integration test: write object at t1 with one relationship; update at t2 adding
    a second relationship. `reconstruct_state_at(id, t1)` returns one relationship. `at t2` returns two.

- [x] **`runtime`: object name index / text lookup**
  - *What:* Phase 11's ask-pipeline must map question keywords to object ids, but the ledger is only
    addressable by id — without this index, `ekos ask` has no retrieval path. Build a full-text
    index (SQLite FTS5 table over object names, kinds, and property keys, maintained at commit time)
    and expose `Runtime::find_objects(query: &str) -> Vec<(KirId, f32)>` returning ranked matches.
  - *Output:* FTS index in the ledger DB; `Runtime::find_objects()`; `ekos query find "<text>"` subcommand.
  - *Test/Validate:* After committing the ecommerce fixture, `find_objects("order")` returns the
    `Order` object as the top-ranked match; `find_objects("zzz-nonexistent")` returns an empty list.

- [x] **`cli`: `ekos query`**
  - *What:* Subcommand with sub-sub-commands: `ekos query object <id>` (prints `ObjectState` as
    JSON), `ekos query neighborhood <id> [--depth N]` (prints subgraph as JSON), `ekos query object
    <id> --at <ISO8601>` (historical). Add `--format json|table` flag for human vs. machine output.
  - *Output:* `ekos query` command with three modes.
  - *Test/Validate:* After `ekos commit`, `ekos query object <id> --format json | jq '.object.name'`
    prints the object name. `ekos query object <unknown-id>` prints `"Not found"` and exits 1.

---

## Phase 11 — AI Runtime

**Goal:** Enable LLM-powered natural language questions answered by grounded, evidenced knowledge.

**Context:** This is the final assembly of all previous phases. The AI Runtime sits on top of the
Runtime (Phase 10) and the LLM layer (Phase 6). When a user asks a question, the AI Runtime retrieves
relevant context from the ledger via the Runtime, constructs a grounded prompt, and returns an answer
that cites its evidence. The LLM never sees raw enterprise systems — only reconstructed, verified knowledge.

**Inputs:** Phase 10 Runtime; Phase 6 LLM integration layer; a populated ledger.

**Outputs:** `ekos ask` CLI command; AI Runtime that cites evidence in every answer.

**Validation:**
```bash
ANTHROPIC_API_KEY=... ekos ask "What tables does the orders system depend on?"
# Response must: answer the question AND cite at least one KirEvidence with source artifact id
```

---

- [x] **AI layer: question → Runtime context → LLM → answer**
  - *What:* Implement `AiRuntime { runtime: Runtime, llm: Box<dyn LlmProvider> }` with `async fn
    ask(&self, question: &str) -> Result<AiAnswer, AiError>`. Pipeline: (1) match question keywords
    to objects via `Runtime::find_objects` (the Phase 10 name index), (2)
    `Runtime::load_neighborhood` for the top-ranked matches, (3) build a grounded prompt
    including the `ObjectState` JSON and ask the LLM to answer using only that context, (4) parse
    LLM response into `AiAnswer { answer: String, evidence_refs: Vec<KirId> }`.
  - *Output:* `AiRuntime` struct; `AiAnswer` type in `crates/runtime/src/ai.rs`.
  - *Test/Validate:* Integration test with mock LLM: assert the prompt sent to LLM contains object
    context JSON. Assert `AiAnswer.evidence_refs` is non-empty.

- [x] **Provider-agnostic LLM interface (Claude first)**
  - *What:* Reuse the `LlmProvider` trait from Phase 6. Wire `AiRuntime` to accept any `Box<dyn
    LlmProvider>`. The `ClaudeProvider` from Phase 6 is the default. Model: `claude-sonnet-4-6`.
    Prompt template: stored in `ekos.toml` `[ai]` section, overridable without code changes.
  - *Output:* `AiRuntime::new(runtime, llm_provider)` constructor; configurable prompt template.
  - *Test/Validate:* Swap `ClaudeProvider` for a `MockLlmProvider` in tests; assert `AiRuntime`
    behaves identically, proving provider independence.

- [x] **Provenance: every answer cites its evidence**
  - *What:* The LLM prompt explicitly instructs the model to end its response with a JSON block:
    `{"cited_evidence": ["<KirId>", ...]}`. `AiRuntime` parses this block, validates each id exists
    in the ledger, and includes them in `AiAnswer.evidence_refs`. If the LLM omits the block, emit
    a `Warning` diagnostic and return the answer with empty refs.
  - *Output:* Parsed `evidence_refs` in every `AiAnswer`; validation that cited ids are real.
  - *Test/Validate:* Integration test: mock LLM returns a response with a valid citation block;
    assert `evidence_refs` contains the cited id. Mock returns response without citation block;
    assert a `Warning` diagnostic is emitted.

- [x] **`cli`: `ekos ask "<question>"`**
  - *What:* Subcommand: `ekos ask "What is the relationship between orders and customers?"`. Calls
    `AiRuntime::ask()`, prints the answer, then prints a `Sources:` section listing each cited
    evidence with its source artifact and location. `--json` flag returns the full `AiAnswer` JSON.
  - *Output:* `ekos ask` subcommand.
  - *Test/Validate:* With a populated ledger and live API key: `ekos ask "list all tables"` returns
    a non-empty answer with at least one cited source. `ekos ask` with no API key configured prints
    a clear error: `"No LLM provider configured. Set ANTHROPIC_API_KEY and provider = 'claude' in ekos.toml."`.

---

## Phase 12 — Enterprise Knowledge Language (EKL)

**Goal:** Define and implement a domain-specific query language for the EKOS knowledge graph.

**Context:** While `ekos ask` answers natural language questions, power users and integrations need
a precise, composable query language with deterministic semantics. EKL is to EKOS what SQL is to
relational databases — it lets users express exactly what they want from the knowledge graph.

**Inputs:** Phase 10 Runtime API (EKL compiles to Runtime calls); Phase 8 CKM schema.

**Outputs:** EKL RFC; parser; interpreter/query planner; `ekos ekl` CLI.

**Validation:**
```bash
ekos ekl "FIND Object WHERE kind = 'Table' RETURN name, evidence"
ekos ekl "FIND Relationship WHERE kind = 'ForeignKey' FROM 'orders'"
```

---

- [x] **RFC: EKL syntax and semantics**
  - *What:* Write `docs/rfcs/0009-ekl.md` (0008 is taken by the LLM-policy RFC) defining EKL
    grammar (EBNF), statement types (`FIND`,
    `WHERE`, `RETURN`, `LIMIT`, `ORDER BY`), supported predicates (equality, range, contains),
    path expressions (e.g., `orders -> customer_id -> customers`), and the formal semantics mapping
    each construct to Runtime API calls.
  - *Output:* `docs/rfcs/0009-ekl.md` with status `Accepted`.
  - *Test/Validate:* RFC includes 10 example queries with expected outputs for the ecommerce fixture.

- [x] **Parser**
  - *What:* Implement `ekl_parse(input: &str) -> Result<EklAst, ParseError>` using `pest` or
    `nom`. The `EklAst` is a typed AST covering all constructs defined in the RFC. Produce helpful
    parse errors (line, column, expected token).
  - *Output:* `crates/ekl/src/parser.rs`; `EklAst` enum.
  - *Test/Validate:* Unit tests for all grammar constructs defined in the RFC. Fuzzing test: random
    strings must not cause panics (only `ParseError`).

- [x] **Interpreter / query planner against the Runtime**
  - *What:* Implement `EklInterpreter { runtime: Runtime }` with `fn execute(&self, ast: &EklAst)
    -> Result<EklResult, EklError>`. `EklResult` is a table of rows (each row is a `HashMap<String,
    serde_json::Value>`). The interpreter translates AST nodes to Runtime calls (`load_object`,
    `load_neighborhood`) and filters/projects results.
  - *Output:* `EklInterpreter` in `crates/ekl/src/interpreter.rs`; `EklResult` type.
  - *Test/Validate:* Integration test: run `FIND Object WHERE kind = 'Table'` against the ecommerce
    fixture ledger; assert result rows contain `orders`, `customers`, `products`.

---

## Phase 13 — Optimizer

**Goal:** Make the compiler fast enough for large enterprises through incremental compilation, parallelism,
and caching.

**Context:** A compiler that re-processes the entire enterprise from scratch every run is unusable at
scale. The Optimizer adds the same capabilities that `make`, Bazel, and Cargo have for code — only
recompile what changed. This phase does not change what is produced, only how quickly.

**Inputs:** All prior phases (the full compiler pipeline); Phase 2 content-addressable artifact store.

**Outputs:** Incremental builds; parallel pass execution; knowledge diff tool.

**Validation:**
```bash
ekos build && ekos build   # second run should be significantly faster (cache hits)
ekos diff <ledger-state-1> <ledger-state-2>   # prints what changed
time ekos build   # benchmark before/after parallelism
```

---

- [x] **Compact storage (RFC 0015)** — dictionary-zstd ledger v2 (`ekos ledger migrate`, 99→39 MB
  on the live estate), EKOS Pack v1 packed artifact segments (`ekos artifact repack`, 214→31 MB
  on disk), compressed snapshots/CKM with retention, `ekos ledger status --storage` instrument,
  `storage_compaction` bench. Devlog 17.
- [~] **Fact-segment engine (RFC 0016, accepted 2026-07-17)** — Phases 1–6 implemented (fact
  model, segments+watermark, EAVT/AEVT/AVET runs, API parity, tantivy, mmap) plus
  `ekos ledger migrate --v3` and the `KnowledgeStore` backend seam with auto-detection.
  Acceptance gate (devlog 18): functional criteria PASS on the real estate. §7 compression
  fully implemented (dict-zstd batches, prefix-delta binary blocks, slim projections,
  ref-only AVET): 98 → 65 MB — the ≥2× size gate is structurally unreachable (truth +
  indexes + tantivy floor ≈ 50 MB vs v2's 39 MB). Gate AMENDED with measurements
  on the table (recorded in the RFC): ≤2× of v2 at equal-or-better latency → PASSES (1.66×).
  LIVE ESTATE PROMOTED to the fact engine (88,637 versions verified; rollback = delete
  facts/). Post-promotion perf fix: counts via AEVT scan, bulk listings via one EAVT pass
  (status 19 s → 71 ms; 4-call MCP session 88 ms). Fresh workspaces still default to SQLite
  until soak completes; pointer-EAVT remains a documented option.

- [x] **Incremental compilation (re-scan changed sources only)**
  - *What:* Before running an `Observer`, compare the current source fingerprint (Git HEAD sha for
    git, mtimes for filesystem, schema version hash for DB) against the fingerprint stored in the
    previous `ObservationPackage`. If unchanged, skip the observation and reuse the cached artifact.
    Implement `fn source_fingerprint(ctx: &ScanContext) -> Fingerprint` in `observation-sdk`.
  - *Output:* Cache-hit path in `ekos build`; "N connectors skipped (cached)" in build summary.
  - *Test/Validate:* Run `ekos build` twice without changing sources; assert second run takes <10%
    of first run time and prints "0 connectors re-scanned".

- [x] **Parallel pass execution**
  - *What:* Update `Scheduler` to detect passes with no data dependency between them and execute
    them concurrently using `tokio::task::spawn`. Passes that share an output artifact (write to the
    same `ArtifactId`) must not run concurrently — the scheduler enforces this via the dependency DAG.
  - *Output:* `Scheduler` with parallel execution mode; `--parallel` flag on `ekos build`.
  - *Test/Validate:* Run `ekos build --parallel` with three independent passes; instrument each pass
    to record start time; assert all three start times are within 100ms of each other.

- [x] **Artifact cache invalidation strategy**
  - *What:* Define when a cached artifact is invalidated: (1) any transitive input artifact has
    changed (content-hash differs), (2) the pass that produced it has a different version, (3) the
    pass configuration has changed. Implement `fn should_recompute(pass: &dyn CompilerPass, inputs:
    &[ArtifactId], store: &ArtifactStore) -> bool`.
  - *Output:* `should_recompute` function used by `PassManager`; "N passes skipped (cached)" in build summary.
  - *Test/Validate:* Change a pass's config in `ekos.toml`; assert the pass re-runs on next build
    even though its input artifacts have not changed.

- [x] **Knowledge diff (what changed between two ledger states)**
  - *What:* Implement `fn diff_ledger(ledger: &Ledger, from: DateTime<Utc>, to: DateTime<Utc>) ->
    LedgerDiff` where `LedgerDiff { added: Vec<LedgerEntryId>, unchanged: usize }`. (No deletion
    from append-only ledger, so "changed" means a new entry superseded an older one for the same
    object.) Add `ekos diff --from <timestamp> --to <timestamp>` CLI.
  - *Output:* `LedgerDiff` type; `ekos diff` subcommand.
  - *Test/Validate:* Write 3 objects at t1, update 1 at t2. `diff_ledger(t1, t2)` returns
    `added.len() == 1` (the updated entry) and `unchanged == 2`.

- [x] **Knowledge merge and branch**
  - *What:* Allow the ledger to have named "branches" (separate SQLite files at `.ekos/ledger/<branch>.db`).
    `ekos branch create <name>` copies the current ledger. `ekos branch merge <name>` appends entries
    from the branch that are not in the main ledger (by entry id). Conflicts (same object updated in
    both branches after divergence) are flagged as diagnostics.
  - *Output:* `ekos branch` subcommand with `create`, `list`, `merge`, `delete`.
  - *Test/Validate:* Create a branch; write one object to each (main and branch); merge; assert main
    contains both objects. Write the same object to both with different values; assert merge produces
    a conflict diagnostic.

---

## Phase 14 — Enterprise Scale Connectors

**Goal:** Extend EKOS to the major enterprise platforms used in large organisations.

**Context:** Phases 0–13 built and proved the compiler with Git, Postgres, SQL Server, and file
system sources. Phase 14 extends the connector set to the platforms that dominate enterprise IT.
Each connector follows the `Observer` trait contract from Phase 3 and is developed, tested, and
shipped independently.

**Inputs:** Phase 3 Observation SDK; vendor API credentials for integration tests.

**Outputs:** One connector plugin per platform; integration test docker-compose or credential fixtures.

**Validation:** For each connector: `cargo test -p plugin-<name> --features integration` passes
with real or vendor-supplied sandbox credentials.

---

- [~] **SAP connector**
  - *What:* Implement `plugins/sap/` using SAP OData APIs or RFC (Remote Function Call) via the
    `nwrfc` binding. Observe: business objects (BAPIs), table definitions, organizational hierarchy.
    Emit `ObservationArtifact`s per object type.
  - *Output:* `plugins/sap/` crate; integration test with SAP sandbox.
  - *Test/Validate:* Integration test: connect to SAP sandbox; assert at least one BAPI artifact
    and one organizational unit artifact are returned.
  - *Status (RFC 0012):* Scaffolded — `SapClient` trait, OData-based `SapODataClient` (untested
    against a live sandbox), `MockSapClient`, `SapObserver`, unit tests. RFC/`nwrfc` intentionally
    not implemented (proprietary native SDK dependency). Live integration test still outstanding —
    needs a real SAP sandbox credential.

- [~] **Salesforce connector**
  - *What:* Implement `plugins/salesforce/` using the Salesforce REST API. Observe: sObjects schema
    (fields, types, relationships), workflow rules, custom objects. Emit one `ObservationArtifact`
    per sObject with its full field metadata.
  - *Output:* `plugins/salesforce/` crate; integration test with Salesforce developer org.
  - *Test/Validate:* Integration test: observe `Account` and `Contact` sObjects; assert field count
    matches Salesforce developer org schema; assert relationship between Account and Contact is captured.
  - *Status (RFC 0012):* Scaffolded — `SalesforceClient` trait, `SalesforceApiClient` (untested
    against a live org), `MockSalesforceClient`, `SalesforceObserver` (captures reference fields as
    the relationship signal), unit tests including an Account/Contact-shaped mock case. Live
    integration test still outstanding — needs a real developer-org credential.

- [~] **Oracle connector**
  - *What:* Implement `plugins/oracle/` using `oracle` crate (ODPI-C bindings). Same surface as
    Postgres connector: tables, constraints, views, stored procedures. Handle Oracle-specific types
    (VARCHAR2, NUMBER, CLOB).
  - *Output:* `plugins/oracle/` crate; integration test with Oracle XE container.
  - *Test/Validate:* Integration test: load fixture schema into Oracle XE; assert same artifact
    types and counts as equivalent Postgres fixture.
  - *Status (RFC 0012):* Scaffolded — `OracleClient` trait, `MockOracleClient`, `OracleObserver`,
    unit tests. `OracleDbClient` (the real driver) is a documented stub returning `NotImplemented`
    — the `oracle`/ODPI-C crate needs native Oracle Instant Client libraries not installable here;
    wiring a real driver and an Oracle XE integration test are still outstanding.

- [~] **Microsoft Fabric / Snowflake connector**
  - *What:* Implement `plugins/fabric/` using Azure Fabric REST API (workspaces, lakehouses,
    datasets) and `plugins/snowflake/` using the Snowflake JDBC/ODBC REST API. Observe: schemas,
    tables, views, warehouse metadata.
  - *Output:* Two crates; integration tests with Fabric trial and Snowflake trial accounts.
  - *Test/Validate:* Integration test per platform: observe a test warehouse schema; assert table
    and view artifacts are returned.
  - *Status (RFC 0012):* Scaffolded — `FabricClient`/`SnowflakeClient` traits, REST-based
    `FabricApiClient`/`SnowflakeApiClient` (untested against live trial accounts), mock clients,
    observers, unit tests. Live integration tests still outstanding — need real trial-account
    credentials for both platforms.

- [ ] **Kubernetes connector**
  - *What:* Implement `plugins/kubernetes/` using the `kube` crate. Observe: Deployments, Services,
    ConfigMaps, Secrets (names only, no values), Ingresses, CRDs. Emit one artifact per resource kind
    plus one per namespace. Map service-to-deployment relationships.
  - *Output:* `plugins/kubernetes/` crate; integration test against a local `kind` cluster.
  - *Test/Validate:* Integration test: deploy a simple two-service app to `kind`; assert both
    `ServiceArtifact`s are present and the service-to-deployment relationship is captured.

- [ ] **Additional connectors on demand**
  - *What:* Placeholder for connectors requested after Phase 14 ships (Jira, Confluence full
    connector, ServiceNow, etc.). Each follows the same pattern: RFC → SDK impl →
    integration test → docs. dbt's own project metadata (not a live-connector shape — see RFC
    0117 below) is already covered.
  - *Output:* Tracked as individual issues/tickets; this item is the backlog bucket.
  - *Test/Validate:* Each connector added here must ship with a passing integration test before merge.

- [~] **Code knowledge expansion — SQL/Pentaho depth, Python/PySpark, notebooks, Databricks,
      Azure Data Factory, metadata-driven pipelines — RFC 0038**
  - *What:* Six-phase roadmap, sequenced by dependency: (1) [x] close existing SQL/Pentaho gaps
    (stored-procedure control flow, snowflake/databricks SQL dialect plugins — RFC 0039, done),
    (2) [x] a real AST-based Python/PySpark analyzer lowering DataFrame chains into the existing
    Transformation IR (RFC 0040, done — verified against a real Databricks Asset Bundle repo: 83
    files, 57 real nodes recovered), (3) Jupyter notebooks (reuses Phase 2 per code cell), (4) a
    Databricks connector (real Jobs API job/task DAGs), (5) an Azure Data Factory connector (also
    where the parameter/variable IR concept for metadata-driven pipelines finally gets designed,
    against ADF's idiomatic `Lookup`+`ForEach` pattern), (6) generalizing that parameterization
    vocabulary back onto Pentaho/PySpark. See RFC 0038 for full detail; each remaining phase gets
    its own just-in-time RFC before it starts.
  - *Output:* `ekos/docs/rfcs/0038-code-knowledge-expansion-roadmap.md`; six follow-up RFCs as each
    phase starts.
  - *Test/Validate:* Per-phase, detailed in each phase's own RFC.

- [x] **Rust source analyzer — real symbols/imports + real Calls edges — RFC 0041**
  - *What:* A direct user request run alongside the RFC 0038 roadmap (not one of its six numbered
    phases): `plugins/rust` (`RustObserver`) + `crates/recovery/src/rust_analyzer.rs`
    (`RustAnalyzerPass`, real AST parsing via `syn`) recognize `use` imports, fn/struct/enum/
    trait/impl-method definitions, and — the headline capability — real intra-file `Calls` edges,
    the first analyzer in the project to populate `RelationshipKind::Calls` (superseding RFC
    0038 Phase 4's original claim to that title). Real-data testing against this repo's own
    ~50-crate workspace (118 files, 1270 symbols, 715 `Calls` edges) found and fixed a real,
    pre-existing bug in the shared `DefaultResolver` identity-resolution code (silently merging
    distinct same-suffix-named symbols across every analyzer, not just this one) — see devlog_41.
  - *Output:* `ekos/docs/rfcs/0041-rust-source-analyzer.md`; `ekos/plugins/rust/`;
    `ekos/crates/recovery/src/rust_analyzer.rs`; bug fix in `ekos/crates/identity/src/lib.rs`.
  - *Test/Validate:* 9 unit tests (`rust_analyzer.rs`) + 3 unit tests (`plugins/rust`) + 1
    regression test (`crates/identity/src/lib.rs`); real pipeline run against `ekos/` itself,
    spot-checked a real `Calls` edge (`PentahoAnalyzerPass::run` → `parse_kettle_xml`) against
    the actual source.

- [x] **Local document connector (PDF/DOCX, text + tables + image OCR) — RFC 0023**
  - *What:* `ekos-plugin-localdocs` observes `.pdf`/`.docx` files under the workspace, extracting
    prose text, tables (heuristic for PDF, structural for DOCX), and OCR'd embedded-image text
    (via a `tesseract` CLI subprocess, no `unsafe`). `LocalDocAnalyzerPass` maps each into a
    `Document` KIR object plus `Table` child objects with `Contains` edges.
  - *Output:* `plugins/localdocs/` crate; `crates/recovery/src/local_docs_analyzer.rs`; wired into
    `build.rs`/`recover.rs` unconditionally (no credential to gate on).
  - *Test/Validate:* Fixture-driven unit tests (20 in the plugin crate, 5 in the analyzer pass, 3
    built from real book content); end-to-end verified against a real generated PDF (table + JPEG
    scan) and DOCX (table + PNG image); further validated against a real 82-PDF, 955MB library
    (devlog 25) — found and fixed a parser panic on malformed real-world PDFs, a single-space
    text-mangling bug, and a table-heuristic false-positive on justified prose; final run produced
    45 `Document` + 30 `Table` objects, 18 with real OCR'd cover text, committed to the ledger.
    Hardened against document-borne prompt injection (devlog 26): strips zero-width Unicode and
    the Unicode tag block from excerpt/table-cell/OCR text before capture, reporting a nonzero
    removal count on the artifact and in logs.

- [x] **Document section indexing — RFC 0024**
  - *What:* Fixed a real, demonstrated bug — `ekos_search` couldn't find content deep inside long
    PDF/DOCX documents (only a 600-char whole-document excerpt was ever indexed). Decomposes each
    document into `Custom("Section")` objects — one per PDF page (real per-page extraction via
    `pdf-extract`) or DOCX character-budget chunk — each independently indexed. Bundled fix:
    `KirObject::indexed_content()` now also includes `ocr_text` (previously never searchable).
  - *Output:* `plugins/localdocs/src/{lib,pdf,docx}.rs`, `crates/recovery/src/local_docs_analyzer.rs`,
    `crates/kir/src/lib.rs`.
  - *Test/Validate:* Unit tests across all four touched crates, including a genuine PDF round-trip
    (built with `lopdf`'s own writer, parsed by the real `PdfParser`). End-to-end verified against
    the real 82-book library (devlog 27) — found and fixed a *second* bug along the way:
    `ekos-identity`'s `DefaultResolver` was merging nearly every page of a book into one canonical
    object (8,624 raw objects → 120 after resolution), fixed by excluding `Custom("Section")` from
    resolution blocking. After both fixes: `ekos_search(query: "replication")` returns 30 real
    matches, including `Cloud Design Patterns.pdf`'s actual "Data Replication and Synchronization
    Guidance" section (pages 211–216) — previously unreachable.

- [x] **Additional document formats: text/Markdown, HTML, email — RFC 0025**
  - *What:* Extends `ekos-plugin-localdocs` beyond PDF/DOCX to `.txt`/`.md` (`TextParser`),
    `.html`/`.htm` (`HtmlParser`, via `html2text`), and `.eml` (`EmailParser`, via `mail-parser`,
    header block + text/plain-preferred body, falling back to HTML-to-text). `DocumentParser`
    gained a default `supported_extensions()` method so one parser struct can serve two
    extensions. `.msg` and email attachments explicitly out of scope.
  - *Output:* `plugins/localdocs/src/{text,html,email}.rs`; `LocalDocsObserver::with_defaults`
    wiring; fixtures under `plugins/localdocs/tests/fixtures/`.
  - *Test/Validate:* Per-parser unit tests plus a direct regression proving zero downstream
    changes: an artifact with a new `doc_format` produces the same `Document`/`Section` KIR
    shape `LocalDocAnalyzerPass` already produces for PDF, and content past the 600-char
    whole-document excerpt cap is searchable via `indexed_content()` for the new formats too.

- [x] **LLM document-semantics extraction pass — RFC 0026**
  - *What:* Closes the gap RFC 0023 explicitly deferred ("an LLM pass — a different, larger
    mechanism"): `DocumentSemanticsAnalyzerPass` reads `Custom("Section")` objects from
    `LocalDocAnalyzerPass`'s output and calls an LLM (whichever provider is already configured
    via `config.llm.provider` — no new provider selection) to extract `Concept` objects and
    `References`/`Custom`-kind relationship edges, each with evidence, so the same real-world
    concept mentioned across different documents can be found and linked — real semantic memory
    for AI tools, surfaced through the existing MCP tools (no new tool). Opt-in only
    (`[document-semantics] enabled = true`) since it's O(sections) LLM calls, unlike every other
    structural pass in this connector.
  - *Output:* `crates/recovery/src/document_semantics_analyzer.rs`; `crates/recovery/src/llm_json.rs`
    (shared JSON-fence-stripping, factored out of `sql_analyzer.rs` too); `ResolverConfig::
    kind_thresholds` + a minimum-name-length blocking guard in `crates/identity/src/lib.rs`;
    `DocumentSemanticsConfig` in `crates/compiler-core/src/config.rs`; gating in
    `crates/cli/src/commands/recover.rs`.
  - *Test/Validate:* Mock-LLM-driven creation/degradation/idempotency tests mirroring
    `sql_analyzer.rs`'s style; two identity-resolution regression tests proving neither
    degenerate outcome — a genuine cross-document Concept merge succeeds, and generic
    short-name Concepts across unrelated documents do not all collapse into one group (the
    devlog_27 Section over-merge failure shape, deliberately *not* repeated for Concepts, which
    unlike Sections must be allowed to merge). `cargo test --workspace`: 166 tests across the
    five touched crates, 0 failures; `cargo clippy --workspace --all-targets` and `cargo fmt
    --check` clean; zero `unsafe` introduced.

- [x] **Marketing Agent v1 — devlog → tweet → approval → X — RFC 0030**
  - *What:* Auxiliary tooling outside the compiler pipeline (devlogs are release notes, not
    enterprise knowledge — deliberately not a `CompilerPass`/`Observer`): `ekos marketing
    publish [devlog] [--yes] [--dry-run]` reads a `devlog_N.md`, classifies its importance
    (deterministic keyword heuristic — LOW skips before any LLM call), drafts a tweet via the
    already-selected `LlmProvider` (RFC 0008), validates it server-side (≤280 chars, mentions
    EKOS, includes the GitHub link, ≤3 hashtags — one retry on failure), gets interactive Y/N/E
    human approval, and publishes to X via a real RFC 5849 OAuth 1.0a-signed `POST /2/tweets`
    (`TwitterPublisher`) or a `NoopPublisher` for `--dry-run`/disabled. `marketing/posted/
    tweets.json` prevents double-posting a devlog; `marketing/logs/marketing.log` records every
    run. Config is `[marketing]`/`[marketing.twitter]` in `ekos.toml` — not the source design
    doc's standalone `marketing/config.yaml`, since this repo has exactly one config file/format.
  - *Output:* New crate `crates/marketing/` (`devlog.rs`, `importance.rs`, `prompt.rs`,
    `tweet.rs`, `oauth1.rs`, `publisher.rs`, `store.rs`); `crates/cli/src/commands/marketing.rs`;
    `MarketingConfig`/`TwitterConfig` in `crates/compiler-core/src/config.rs`; `marketing/`
    directory (README, template, runtime-created `posted/`/`logs/`).
  - *Test/Validate:* 44 new tests (37 in `ekos-marketing` incl. an RFC 2202 HMAC-SHA1 vector and
    OAuth1 determinism/sensitivity checks, 2 config tests, 5 CLI-orchestration tests); `cargo
    build/test/clippy -D warnings/fmt --check` all pass across the full workspace. Exercised live
    against real devlog content through the actual binary: `ekos marketing publish 28 --dry-run
    --yes` correctly parses and classifies (High) then fails with a clear "no API key" error
    (expected — no credentials in this environment); the LOW-importance skip and duplicate-post
    skip paths were run end-to-end with a synthetic devlog and a seeded `tweets.json`.
    `TwitterPublisher` itself has not been exercised against a live X account — open item in the
    RFC, not silently assumed correct.

---

## Phase 15 — Unified Transformation Semantics

Target scenario: reproducing a legacy Pentaho (Kettle) ETL job's business logic in a new pipeline,
with one rule changed, using EKOS instead of manually reading `.ktr`/`.kjb` XML and Confluence
tribal knowledge. A Pentaho step, a SQL `SELECT`, a `VIEW`, a stored procedure, and a function are
all the same underlying concept — a transformation of data from sources to a sink through
filter/join/aggregate/calculate operations — so every format compiles into one shared
Transformation IR before becoming Object/Relationship/Evidence, rather than N incompatible
per-format semantic models that cannot be diffed against each other. See
`ekos-transformation-semantics-plan.md` (repo root) for the full phase-by-phase implementation
plan.

**Status: all 8 phases complete** (0 RFC → 3 Pentaho → 1 IR → 2 SQL → 5 MCP tools → 6 agents →
4 identity resolution → 7 benchmark), per the plan's own phase order. One follow-up identified by
Phase 7's benchmark, not blocking: canonicalize `Join`/`Calculate` node text across producers so
`ekos_transformation_diff` doesn't report spurious changes there for semantically-identical logic.

- [x] **RFC 0027 — Unified Transformation Semantics**
  - *What:* Defines the `TransformNode`/`TransformGraph` IR (`Source`, `Filter`, `Join`,
    `Aggregate`, `Calculate`, `Sink`, and an explicit `Unmapped` for anything unparseable —
    recorded as evidence, never silently dropped) and how it lowers into
    `KirObject`/`KirRelationship`/`KirEvidence` via `ObjectKind::Custom("TransformNode")`, following
    the `Custom(...)` idiom RFC 0024/0026 already established. Argues deterministic SQL/Pentaho
    parsing is still observation-layer fact collection (same input always produces the same IR,
    zero judgment calls), while labeling *what a step means for the business* is recovery-layer
    interpretation, explicitly out of scope here. Confirms content-addressability (no
    non-deterministic fields) and append-only ledger fit (`Uuid::new_v5`-scoped ids per
    `(source_path, node_index)`, mirroring RFC 0026's `Concept` id scheme, so a later re-parse is a
    new version at a stable id, never a mutation). Flags cross-system identity resolution over
    Transformation-IR objects as its own later phase/RFC, not folded in here.
  - *Output:* `docs/rfcs/0027-unified-transformation-semantics.md`.
  - *Test/Validate:* RFC review per the mandatory workflow; no implementation code in this RFC by
    design (Phase 0 of the plan).
- [x] **Phase 1 — Transformation IR implementation** (`crates/semantic/src/transform_ir.rs`):
  `TransformNode`/`TransformGraph`/`TransformOrigin` types, `lower_to_kir`, one
  deterministic-serialization test per node variant written before the variant (TDD). No
  format-specific parser yet. Every IR node lowers to `ObjectKind::Custom("TransformNode")` with
  a `node_type` property, one evidence record citing the source path, and `Filter.condition`/
  `Calculate.expr` land in `properties["excerpt"]` so they're searchable via `ekos_search`/
  `ekos ask` for free. Deterministic ids for both objects and evidence
  (`transform_node_kir_id`/`transform_evidence_kir_id`, `Uuid::new_v5`-scoped per
  `(source_kind, source_path, node_index)`) — evidence ids had to be made just as deterministic
  as object ids, since `KirEvidence::new`'s default random id otherwise breaks the ledger's
  no-op-on-unchanged-content guarantee (`obj.evidence: Vec<KirId>` is part of what
  `content_signature` hashes). 16 tests, `cargo test --workspace`/`clippy --workspace
  --all-targets`/`fmt --check` all clean.
- [x] **Phase 2 — SQL analysis**: `crates/recovery/src/sql_transform_analyzer.rs`'s
  `SqlTransformAnalyzerPass` (pure structural, no LLM — distinct from `sql_analyzer.rs`'s
  DDL-only, LLM-enriched `SqlAnalyzerPass`) walks `sqlparser` ASTs for `SELECT`/`CREATE VIEW`
  (near-direct AST → IR: `FROM`/`JOIN` → `Source`/`Join`, `WHERE` → `Filter`, `GROUP BY` +
  aggregate projections → `Aggregate`, other computed projections → `Calculate`, a `VIEW`'s name
  → `Sink`) and stored procedures/functions at MVP scope: `CREATE PROCEDURE` bodies are pre-parsed
  by `sqlparser` into `Vec<Statement>` natively (MSSQL), so embedded `SELECT`s become real
  fragments and anything else becomes `Unmapped` with reason `"control flow present, not
  modeled"`; `CREATE FUNCTION` bodies (Postgres `AS $$ ... $$`) are opaque string literals to
  `sqlparser`, so a `;`-split-and-reparse heuristic extracts embedded `SELECT`s the same way.
  Dialects: native `PostgreSqlDialect`/`MsSqlDialect`/`DatabricksDialect` (Databricks coverage
  against real Spark SQL extensions not independently verified, documented not blocking);
  Informix has no dedicated `sqlparser` dialect, falls back to `GenericDialect` with accepted
  incomplete coverage, per the plan's explicit scope. `SqlTransformStats::coverage_percent()` is
  the readiness metric, printed by `ekos recover` as `"Transformation IR nodes (SQL): N total, X%
  mapped"`, registered alongside the existing DDL pass for every `.sql` file found. Dialect
  selection is not yet wired to `ekos.toml` (defaults to `"generic"` in `recover.rs`'s SQL-file
  walk) — flagged as follow-up, not blocking. 14 new tests covering the plan's own golden-example
  list (simple SELECT+WHERE, SELECT+JOIN, SELECT+GROUP BY, VIEW wrapping a multi-table query,
  stored procedure with embedded SELECT + non-SQL statement) plus CTE/dialect/coverage edge cases.
  `cargo test --workspace`/`clippy --workspace --all-targets`/`fmt --check` all clean.
- [x] **Phase 3 — Pentaho plugin**: `plugins/pentaho`'s `PentahoObserver` walks the workspace for
  `.ktr`/`.kjb` files and captures raw XML verbatim (no interpretation — that's fact collection,
  same split as `LocalDocsObserver`/`LocalDocAnalyzerPass`); `crates/recovery/src/
  pentaho_analyzer.rs`'s `PentahoAnalyzerPass` parses that XML via `roxmltree` (new workspace
  dependency — none existed before this phase) and maps steps to `TransformNode`s per the table:
  `TableInput`→`Source`, `FilterRows`→`Filter`, `Calculator`→`Calculate`,
  `DatabaseJoin`/`MergeJoin`→`Join`, `GroupBy`→`Aggregate`, `TableOutput`→`Sink`, anything else→
  `Unmapped` with the raw step XML preserved verbatim as evidence. `.kjb` job entries (orchestration,
  not data transformation) are always `Unmapped`, honestly, rather than forced into the mapping
  table. `PentahoStats::coverage_percent()` is the phase's readiness metric, printed by `ekos
  recover` as "Transformation IR nodes: N total, X% mapped". No real `.ktr`/`.kjb` sample files were
  available — synthetic fixtures per the implementation plan's explicit fallback, XML shapes
  documented as best-effort against Pentaho's known step-metadata conventions, not verified against
  a real export (flagged as follow-up once one is available). 14 new tests (4 observer, 10
  analyzer); `cargo test --workspace`/`clippy --workspace --all-targets`/`fmt --check` all clean.
- [x] **Phase 4 — Cross-system identity resolution**: RFC 0029 written and accepted first. New,
  deliberately separate `find_cross_system_candidates` (`crates/identity/src/cross_system.rs`,
  not a `DefaultResolver` config tweak — that resolver already excludes `Custom("TransformNode")`
  from its own blocking, the opposite posture cross-system matching needs) scores every pair of
  `Table`/`TransformNode` `Source`/`Sink` objects on column-name overlap (Jaccard, factored out to
  `similarity::column_names`/`jaccard`, now shared with RFC 0007's `structural_score`), naming-
  pattern similarity (schema-prefix + ETL-affix stripping, then Jaro-Winkler), and column-type
  compatibility (only when both sides carry typed columns) — signals degrade gracefully when
  absent rather than penalizing the pair. Candidates are written by a new `ekos identity scan` CLI
  command as `unconfirmed` `RelationshipKind::Custom("SameAs")` relationships (never auto-merged,
  never consumed by `DefaultResolver`/`apply_merges`), idempotent against pairs already known. A
  new `ekos_identity_review(relationship_id, decision)` MCP tool — the first write-capable tool,
  explicitly scoped to `SameAs` relationships only — confirms/rejects, writing a `KirEvent` to the
  ledger via new `append_event`/`get_event` surface added to `KnowledgeStore`/`Ledger`/`FactLedger`
  (the first real use of `EntryType::Event`, previously defined but never written anywhere).
  `demo/agents/identity-reviewer.md`'s "not yet wired" status note removed per the RFC's own
  acceptance criterion; new Act 10 in `demo/DEMO.md`. Rehearsed for real: a scratch workspace with
  a real `customers` table and a real `.ktr` job reading `dbo.cust_mstr`, `ekos identity scan`
  found the candidate and wrote it unconfirmed, and a real `ekos_identity_review` JSON-RPC call
  confirmed it end-to-end. 9 new tests in `cross_system.rs` (including the exact three-system
  `cust_mstr`/`customers`/`gold.dim_customer` scenario), 3 in `identity.rs`, 5 in `mcp.rs`, 2
  ledger event round-trip tests. `cargo test --workspace`/`clippy --workspace --all-targets`/`fmt
  --check` all clean.
- [x] **Phase 5 — MCP tools**: RFC 0028 written and accepted first, then implemented in
  `crates/cli/src/commands/mcp.rs`. `ekos_transformation_explain(id, max_hops?)` walks a
  Transformation IR chain upstream from `id` via `Runtime::trace_impact(id,
  ImpactDirection::Dependents, [Custom("FeedsInto")], max_hops)` — reusing `ekos_impact`'s exact
  mechanism, no new graph-walking code — and renders each `Source`/`Filter`/`Join`/`Aggregate`/
  `Calculate`/`Sink`/`Unmapped` node into a human-readable summary with resolved evidence (source
  path + fragment) per step, so every claim is traceable. `ekos_transformation_diff(old_id,
  new_id, max_hops?)` walks both chains and reports added/removed sets per node-type bucket
  (sources, sinks, filters, joins, aggregates, calculates) plus `Unmapped` counts — text-level set
  diffing over each node's rendered value, not a typed expression AST diff, per RFC 0027's own
  Open Question resolution (no consumer exists yet to justify building one). Real bug caught by
  the tests before merge: `ImpactDirection::Dependents` (not `Dependencies`) is the correct
  direction for walking upstream along `FeedsInto` edges — confirmed against `trace_impact`'s
  actual loop, not assumed from the enum variant names. 6 new tests (explain with evidence,
  unknown-object error, diff added/removed, diff-of-identical-chains-is-empty); `tools/list`'s
  asserted tool order updated. `cargo test --workspace`/`clippy --workspace --all-targets`/`fmt
  --check` all clean.
- [x] **Phase 6 — Agents**: `demo/agents/legacy-logic-recoverer.md` (sonnet) explains a
  Pentaho/SQL transformation chain via `ekos_transformation_explain`, citing evidence per step and
  flagging `Unmapped` portions honestly rather than guessing. `demo/agents/identity-reviewer.md`
  (sonnet) is written ahead of its dependency — batches unconfirmed cross-system identity
  hypotheses via `ekos_identity_review`, which is Phase 4 (not yet implemented); the agent
  definition carries an explicit Status note saying so. `impact-analyst`/`estate-architect` reused
  as-is (no changes needed). New Act 9 in `demo/DEMO.md`: recover Pentaho logic → check impact →
  draft new pipeline with a modified rule → diff against the original — rehearsed for real this
  session (not just written): a scratch workspace with one real `.ktr` file and one real SQL
  `CREATE VIEW` replacement, run through the actual `build → recover → resolve → compile → commit`
  pipeline and queried via real `ekos mcp serve` JSON-RPC calls (not a mocked transcript).
  `ekos_transformation_diff` correctly reported exactly one filter changed
  (`status = 'active'` → `status = 'active' AND region = 'EU'`) and every other bucket (sources,
  sinks, joins, aggregates, calculates, unmapped) unchanged. **Found and fixed a real bug live
  during rehearsal**: `ekos resolve` collapsed all 3 nodes of one pipeline into one canonical
  object at confidence 0.99 — the same `Custom("Section")` name-prefix over-merge shape from
  devlog 27/28, now hitting `Custom("TransformNode")` for the identical reason. Fixed by adding
  `Custom("TransformNode")` to `DefaultResolver`'s blanket kind-exclusion list
  (`crates/identity/src/lib.rs`), alongside `Section` — each node is already deterministically
  identified by `(source, node index)`, so no two distinct nodes can legitimately be the same
  entity. New regression test
  `transform_node_objects_are_never_merged_even_with_shared_source_prefix`. Re-verified against a
  full clean rebuild after the fix: zero merge proposals, all 6 nodes across both pipelines stayed
  distinct. `cargo test --workspace`/`clippy --workspace --all-targets`/`fmt --check` all clean.
- [x] **Phase 7 — End-to-end benchmark**: `crates/cli/tests/transformation_benchmark.rs` — a real
  Pentaho job (2 source tables, filter, join, calculated field, sink) and a real SQL `CREATE VIEW`
  redraft with one changed rule, run through the full pipeline, queried exclusively through
  `ekos_ekl`/`ekos_state`/`ekos_transformation_explain`/`ekos_transformation_diff` (no fixture
  file text read after setup — a permanent regression test, not a one-off script). Results: 100%
  coverage (zero `Unmapped` nodes on either side), every explanation step evidenced, the diff
  correctly isolated exactly the one changed filter rule. Real gap found and recorded, not hidden:
  `Join`/`Calculate` node text differs syntactically between the Pentaho and SQL producers for
  identical underlying logic (join-key tuple order reversed; calc-expression syntax differs) — the
  benchmark test deliberately does not assert those two buckets as unchanged, since asserting that
  would currently be false. Decision per the plan's own instruction: Phase 2 needs a small, bounded
  follow-up (canonical join-key ordering + calc-expression rendering) before `joins`/`calculates`
  diffing is trustworthy across producers; Phase 4 needs no further work (this benchmark doesn't
  exercise cross-system naming, already covered separately by Act 10's live rehearsal).
- [x] **Bug fix (opportunistic, unrelated to the IR work): `ekos ask` now honors
  `config.llm.provider`** — `crates/cli/src/commands/ask.rs` previously hardcoded
  `AnthropicProvider` directly, so it failed with "No LLM provider configured" even when
  `[llm] provider = "ollama"` was set and already working for `ekos recover` in the same
  workspace (RFC 0021 added Ollama support to the recovery path only). Fixed by calling
  `recover.rs`'s `build_llm_provider` (now `pub(crate)`) instead of duplicating provider-selection
  logic. Regression test `ask_selects_ollama_provider_when_configured` mirrors
  `recover.rs`'s existing selection tests. `cargo test --workspace`, `cargo clippy --workspace
  --all-targets`, `cargo fmt --check` all clean.

---

## Ongoing / Cross-cutting

These items have no single phase — they must be maintained and grown throughout the entire project lifecycle.

---

- [x] **Benchmark suite (`benchmark/`) — one benchmark per compiler pass**
  - *What:* Use `criterion` crate. One benchmark binary per phase-significant pass: `observation_git`,
    `sql_analyzer`, `identity_resolver`, `semantic_compiler`, `ledger_write`, `runtime_load_neighborhood`.
    Each benchmark uses a fixed fixture dataset so results are comparable across commits. Scope the
    PR-checklist benchmark requirement: benchmarks are mandatory only from Phase 4 onward (once real
    passes exist) and only for performance-relevant changes — scaffolding, CLI plumbing, and docs
    PRs in Phases 0–3 are exempt. A benchmark of an empty pass manager measures nothing.
  - *Output:* `benchmark/benches/*.rs`; `cargo bench` produces HTML reports in `target/criterion/`.
  - *Test/Validate:* `cargo bench` exits 0. CI stores benchmark results as artifacts. Any regression
    > 20% triggers a CI warning comment on the PR.

- [x] **Integration test harness (`tests/`) using real fixture data**
  - *What:* `tests/fixtures/` contains: `ecommerce.sql` (Postgres schema), `sample_project/` (small
    directory tree), `sample_docs/` (Markdown files), `git_fixture/` (a small committed git repo).
    `tests/integration/` contains end-to-end tests that run the full pipeline (build → recover →
    compile → commit → query) against these fixtures without external services.
  - *Output:* `tests/fixtures/`; `tests/integration/` test binaries; `cargo test --test integration` passes.
  - *Test/Validate:* `cargo test --test integration` from a clean clone with no external services
    running exits 0. Every phase's Validation section is covered by at least one integration test.
  - *Status:* Done, with near-real open-source fixtures rather than purely synthetic ones:
    `northwind.sql` (real 13-table Microsoft Northwind schema, MIT-licensed) added alongside
    `ecommerce.sql`; `git_fixture/odoo_utm.bundle` (39 real commits from `odoo/odoo`'s `addons/utm`
    module, LGPL-3.0, path-filtered via `git-filter-repo`, vendored as an offline-cloneable bundle);
    `sample_docs/` added. 3 end-to-end tests in `tests/integration/tests/integration.rs`. This pass
    caught and fixed two real pre-existing bugs the tiny synthetic fixtures never exercised: (1)
    `DefaultResolver`'s name-only similarity scoring falsely merged distinct tables sharing a name
    prefix (`orders`/`order_items`, `Employees`/`EmployeeTerritories`) — fixed by making the
    structural-similarity term use real column-overlap when column data is available; (2)
    `GitAnalyzerPass` read commit fields (`sha`, `author_name`, `files_changed`) at the wrong JSON
    nesting level, so it never produced a real `CoupledWith` relationship against any actual
    repository — fixed the indexing and tightened the two tests that had been silently passing
    despite the bug. Scope note: covers one comprehensive end-to-end test per fixture dataset
    through build→recover→resolve→compile→commit→query, not one test per every phase 0–14
    validation criterion.

- [ ] **Secrets management and sensitive-data policy**
  - [x] *Redaction pass* — RFC 0043 (`ekos/docs/rfcs/0043-secrets-and-pii-redaction.md`,
    devlog_43). A built-in, non-disable-able pattern table (AWS/GitHub/Slack/Google/Stripe token
    shapes, PEM private-key blocks, JWTs, generic `key/secret/password/token = value` assignments)
    redacts matched spans from all observed content before it reaches the artifact store or the
    ledger (`ekos_common::redaction`, wired into `build.rs`'s central artifact loop and
    `recover.rs`'s four direct-file-read blocks); a built-in excluded-file glob list (`.env`,
    `*.pem`, `id_rsa*`, …) drops near-100%-secret files entirely rather than redacting them.
    `[security]` in `ekos.toml` only extends the baseline (`extra-patterns`,
    `extra-excluded-globs`) — no way to disable it. Scope note: this is emails/national-IDs-style
    *generic* PII in free text — email addresses in prose are not yet covered (only credential-
    shaped secrets); structured connector-modeled PII (git commit author name/email) is
    intentionally exempt, see the RFC's Non-goals.
  - [ ] *Env-var-only connector secrets* — partly done: Migrate connection aliases have no
    password field, only `secret-env` (RFC 0154). Still open: a literal `password = "…"` is
    silently ignored rather than refused, and `ekos doctor` does not check the variables. Original note: Connectors need DB passwords and API
    tokens (Postgres, Salesforce, SAP). Standardise: all secrets referenced by env-var name in
    `ekos.toml` (e.g., `password_env = "PG_PASSWORD"`), never as literal values; `ekos doctor`
    verifies referenced vars exist.
  - [ ] *Data retention/erasure RFC* — not yet done. GDPR right-to-erasure vs. the append-only
    ledger guarantee is still an open tension RFC 0043 explicitly did not resolve (redaction stops
    *new* secrets from being stored; it does not provide a way to erase something already
    committed before this RFC shipped).
  - *Test/Validate (remaining):* A config containing a literal `password = "..."` fails validation
    with a clear error (env-var-only secrets, not yet built).

- [ ] **Multi-project/estate-scale follow-ups (RFC 0044)**
  - [x] *Object-identity fix* — `build.rs`'s `File` objects are now project-qualified
    (`"project"` property + id-hash qualification) when `[observe] paths` lists more than one
    entry, closing a real silent-merge bug for two projects sharing a same-relative-path file.
  - [x] *Hierarchical rollups* — `ekos_semantic::rollup` synthesizes one `Rollup` object per
    directory/project group (≥2 members), run in `ekos commit` (not `ekos compile` — see
    devlog_44 for why the first placement produced zero real rollups against this repo's own
    ledger despite passing every unit test). Deterministic, zero-LLM: real member counts +
    boundary-relationship counts + `Contains` links to every member. Surfaced in
    `Architecture.md`'s new `## Subsystems` section (RFC 0042's curated docs).
  - [x] *Analyzer-owned id-collision risk beyond `File`* — closed for four of five, RFC 0079 /
    `devlog_82`. `build.rs` writes a `"project"` field onto every artifact's `data` object at the
    RFC 0043 redaction choke point (absent for the single-path case); a new shared
    `ekos_common::project::project_qualify` helper qualifies id-hash inputs only, never displayed
    names. Wired into `local_docs_analyzer.rs`, `rust_analyzer.rs`, `python_analyzer.rs`,
    `git_analyzer.rs`'s `CoupledWith`. Live-verified: a real two-project fixture with an
    identically-named/shaped Rust file in each produced two distinct `RustSymbol` ids (caught and
    fixed a real bug in the first attempt — see devlog for the live-test failure that found it).
    - [x] *`github_analyzer.rs`'s `file_kir_id` — fixed 2026-09-04 (tech-debt paydown planning
      pass).* Turned out not to need guessing which `[observe] paths` entry a PR/issue's file path
      belongs to — `build.rs`'s central choke point already stamps `data.project` onto **every**
      connector's artifact (GitHub items included, same as git/rust/python), the item's `ItemData`
      struct just never had a field to read it back into, so it was silently dropped by
      `serde_json::from_value`. Fixed: added `project: Option<String>` to `ItemData`, qualify
      `path` via `ekos_common::project::project_qualify` before `file_kir_id` — verified
      byte-identical to `build.rs`'s own `id_key = format!("{project_key}:{rel_str}")` scheme via
      a direct id-equality test, not just "it runs." Before this fix, a `References` edge silently
      pointed at a `KirId` that no longer matched `build.rs`'s own project-qualified `File` object
      the moment a workspace had more than one `[observe] paths` entry — dangling, not colliding.
  - [ ] *Per-sub-project curated docs* — not yet done. `ekos docs generate` (any layout) reads the
    whole ledger; there's no way to scope curated output to one project within a shared estate
    ledger. Today this requires N separate `ekos.toml`/`.ekos` setups (confirmed this session for
    Databricks/ADF). The `"project"` property RFC 0044 added is exactly what this would key off of.
  - [ ] *Opt-in LLM prose per rollup* — not yet done. Mirror `docs-gen`'s `--prose` (RFC 0035
    Phase 5) exactly: one `AiRuntime::ask`-shaped, citation-validated call per rollup, cost estimate
    shown and confirmed before spending.
  - [ ] *`ekos_summarize` MCP tool* — not yet done. A tool that jumps straight to the nearest
    enclosing rollup for a given object id. Not blocking — rollups are ordinary `KirObject`s, so
    `ekos_search`/`ekos_neighborhood`/EKL already surface them for free.
  - *Test/Validate (remaining):* Same-relatively-named-file collision test extended to a non-`File`
    kind (e.g. two projects each with a `RustSymbol` at the same qualified name) to prove the
    analyzer-owned fix once built; `ekos docs generate --layout curated --project <name>` (or
    equivalent) produces output scoped to one project's objects only.

- [ ] **`docs/rfcs/` — RFC per feature, accepted before implementation**
  - *What:* Maintain the RFC process from Phase -1 throughout the project. New RFCs follow the
    `0000-template.md`. An RFC is merged only when: all open questions are answered, at least one
    review has been completed, and the status is set to `Accepted`. The RFC number is referenced in
    all code and commit messages that implement the feature.
  - *Output:* Every feature in phases 0–14 has a corresponding accepted RFC.
  - *Test/Validate:* Before starting any phase, confirm its RFC file exists in `docs/rfcs/` with
    status `Accepted`. `git log --grep='RFC'` finds references in commit messages for every phase.

- [ ] **Every public API has rustdoc with example**
  - *What:* Every `pub` function, struct, trait, and enum in every crate must have a `///` doc comment
    with at least one sentence and one `# Example` block that compiles (`cargo test --doc`). No
    `#[allow(missing_docs)]` attributes permitted.
  - *Output:* `cargo doc --workspace --no-deps` produces zero warnings. `cargo test --doc` passes.
  - *Test/Validate:* Add `#![deny(missing_docs)]` to each crate's `lib.rs`. CI runs `cargo doc
    --workspace --no-deps 2>&1 | grep warning` and fails if any match is found.

- [ ] **RFC 0045 — hosted demo server (peer-validation MVP)**
  - *What:* A small, fixed two-repo hosted demo (`ekos/crates/demo-server`): pre-baked, pre-rendered
    curated docs for EKOS-self and one clean external repo (`sharkdp/fd`), plus one evidence-cited
    `POST /ask` endpoint (a thin adapter around `AiRuntime::ask`, unmodified). Built to answer a
    strategic question, not a roadmap phase: narrow EKOS to one painful task (making sense of a
    codebase without hitting an LLM's context-window ceiling, devlog_44's framing) and get it in
    front of ~20 peer architects/senior engineers in a 5–10 minute demo. See `devlog_45.md` and
    `ekos/docs/rfcs/0045-hosted-demo-server.md`. Deliberately not general self-serve ingestion — a
    fixed catalog only, see the RFC's Non-goals.
  - *Output:* `ekos/crates/demo-server/` (axum server + `prerender` bake binary); `cli`'s
    `build_llm_provider`/`ai_config` widened `pub(crate)` → `pub` for reuse.
  - *Status:* Implemented and, as of RFC 0046/devlog_46, **live-tested end to end with a real
    OpenAI key** — build/test/clippy/fmt clean across the workspace; boot-time key-check, rate
    limiting, static doc serving, unknown-repo handling, and real `/ask` calls against both baked
    ledgers all confirmed working. A real, reproducible pre-vetted question list now exists (see
    devlog_46's table). **Still not fully demo-ready**: the 5–10 minute script hasn't been
    rehearsed against a real person — that's the one remaining step, and it needs a live human.
  - *Test/Validate (remaining):* Time the full script against someone unfamiliar with EKOS, under
    10 minutes including one live question — use a question from devlog_46's confirmed-good list,
    not an untested one; the same session's live testing found real per-question variance (see the
    two new follow-up items below).

- [ ] **RFC 0046 — OpenAI LLM provider**
  - *What:* `OpenAiProvider` (`ekos/crates/recovery/src/openai.rs`), wired into
    `build_llm_provider`'s existing provider-selection `match` (RFC 0021's extension point) via
    `config.llm.provider = "openai"`. Built specifically to unblock RFC 0045's demo server when no
    `ANTHROPIC_API_KEY` was available. See `ekos/docs/rfcs/0046-openai-llm-provider.md` and
    `devlog_46.md`.
  - *Output:* `recovery/src/openai.rs`; `demo-server`'s `RepoEntry` gained `llm_provider`/
    `llm_api_key_env`/`ai_max_tokens` catalog-level overrides (so the demo can force OpenAI without
    editing EKOS-self's real `ekos.toml`); `.env` loading in `demo-server` matching the existing
    `marketing/.env` pattern.
  - *Status:* Done. Live-verified against both catalog repos with a real key.
  - *Test/Validate:* `OpenAiProvider` unit tests (`model_name`, `temperature: 0`); `build_llm_provider`
    provider-selection test; `demo-server`'s boot-check test extended for the `"openai"` branch;
    full workspace `cargo build/test/clippy/fmt` clean.

- [x] **RFC 0047 — Claims and temporal validity (graph layer)**
  - *What:* The graph-layer slice of `EKOS_World_Engine_Development_Plan.md` (a much larger,
    not-yet-decided proposal to pivot EKOS toward a general knowledge-graph + multi-agent
    simulation platform — see this session's written analysis and `devlog_47.md`). Three additive
    extensions to existing types, no new primitives: `valid_from`/`valid_until` on
    `KirRelationship`; `is_pending_review()` generalized from RFC 0029's hardcoded
    `Custom("SameAs")` to any relationship kind carrying the same `status` convention;
    `object_history`/`relationship_history` on both `KnowledgeStore` backends and `Runtime`. See
    `ekos/docs/rfcs/0047-claims-and-temporal-validity.md`.
  - *Output:* `kir/src/lib.rs`, `ledger/src/lib.rs`, `ledger/src/fact_ledger.rs`,
    `runtime/src/lib.rs`, `runtime/tests/graph_layer_fixture.rs` (5-person/3-org/10-event/
    15-relationship/5-claim fixture, both ledger backends).
  - *Status:* Done. A real bug in the first draft of the generalized `is_pending_review()` was
    caught before merge — narrowing the check to `== "unconfirmed"` would have let a *rejected*
    identity candidate leak back into traversal, since `ekos_identity_review`'s `decision` is
    `"confirmed"` or `"rejected"`, not just `"unconfirmed"`/`"confirmed"`. Fixed to
    `!= "confirmed"`, matching the original's actual (safer) semantics.
  - *Test/Validate:* 16 new unit tests across `kir`/`ledger`/`fact_ledger`/`runtime` plus the
    2-backend integration fixture; full workspace `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* no new
    `KirClaim` type, no claim-review MCP tool, no `valid_from`/`valid_until` on `KirObject`, and no
    World Model / Agent Model / Simulation Engine code — the source document's Phase 3 onward
    remains an open strategic decision, not started.

- [x] **RFC 0048 — World Model**
  - *What:* The next step in `EKOS_World_Engine_Development_Plan.md`'s own recommended
    development order (§44), immediately after RFC 0047's graph-layer/temporal-state work — user
    confirmed continuing toward the World Engine vision, one RFC at a time. `EventKind` gains a
    `Custom(String)` escape hatch (mirroring `ObjectKind`/`RelationshipKind`); a new `World`
    read-model (`runtime/src/lib.rs`, alongside `ObjectState`/`ImpactHop`) plus
    `Runtime::build_world` compute the induced subgraph over a scoped entity set, current or
    historical. Resources and channels are documented `properties`/`Custom("Channel")` conventions,
    not new primitives. See `ekos/docs/rfcs/0048-world-model.md` and `devlog_48.md`.
  - *Output:* `kir/src/lib.rs`, `runtime/src/lib.rs`, `runtime/tests/graph_layer_fixture.rs`
    (extended with a `Channel` object + 2 new World-scoped tests, both ledger backends).
  - *Status:* Done. Deliberately **no new storage** — `World` is a computed projection over
    existing `KnowledgeStore` queries, not a persisted entity, matching the existing
    `ObjectState`/`ImpactHop` read-model pattern rather than the source document's literal
    "world is a stored graph+state structure" framing.
  - *Test/Validate:* 5 new unit tests (`kir` + `runtime`) plus 2 new integration tests extending
    RFC 0047's fixture; full workspace `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* no Agent
    Model / Decision Engine / Action System / Simulation Engine code; no `World` persistence path;
    no `ekos world create`/`ekos simulate` CLI commands; no dedicated `ekos-world` crate.

- [x] **RFC 0049 — Agent Model (definitions, beliefs, knowledge, observation)**
  - *What:* The next step in `EKOS_World_Engine_Development_Plan.md`'s own recommended development
    order (§44), immediately after RFC 0048's World Model — user confirmed continuing toward the
    World Engine vision, one RFC at a time. `ObjectKind::Custom("SimulatedAgent")` (a distinct kind
    from the pre-existing `ObjectKind::Agent`, which means something else — a discovered AI agent
    definition artifact, not a simulation participant) with `role`/`goals`/`fears`/`resources`
    `properties` conventions; beliefs reuse RFC 0047's claim machinery unmodified
    (`Custom("Trusts")`/etc. for beliefs about existing entities, `Custom("Proposition")` +
    `Custom("Believes")` for free-form propositional beliefs — closing a limitation RFC 0047 had
    explicitly named as deferred); knowledge as `RelationshipKind::Custom("Knows")`, a confirmed
    (non-claim) fact; `Runtime::agent_observation` built directly on RFC 0048's `build_world`. See
    `ekos/docs/rfcs/0049-agent-model.md` and `devlog_49.md`.
  - *Output:* `runtime/src/lib.rs` (`World.events` field + `build_world` event fallback,
    `Runtime::agent_observation`), `runtime/tests/graph_layer_fixture.rs` (extended with `Knows`
    edges from two fixture people to different event subsets, both ledger backends).
  - *Status:* Done. Found and fixed a real gap in RFC 0048's own `build_world` while implementing
    this RFC: it only ever tried `get_object`/`object_at` for scope ids, silently dropping any id
    that resolved to an event instead. This RFC's own worked example (agents that `Know` about
    events, not just objects) exercised the gap immediately. Fixed by adding
    `events: Vec<KirEvent>` to `World` and a `get_event` fallback in `build_world`, filtered by
    `occurred_at <= at` when historical.
  - *Test/Validate:* 5 new unit tests (`runtime`) plus 2 new integration tests extending RFC 0047/
    0048's fixture, both ledger backends; full workspace `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* no
    Decision Engine / Action System / Simulation Engine code; no memory-type taxonomy
    (short-term/long-term, belief revision over simulation rounds); no `ekos agent create`/
    `ekos interview` CLI commands; no enforcement of internally-consistent agent beliefs. Also not
    done: a dedicated test constructing `SimulatedAgent`/`Proposition`/`Believes` end-to-end (the
    RFC argues, correctly per RFC 0047's generalization, that these need no new code — but no test
    in this diff proves it beyond argument; noted as still open in `devlog_49.md`).

- [x] **RFC 0050 — Decision Engine, Action System, Simulation Engine**
  - *What:* Phases 5-7 of `EKOS_World_Engine_Development_Plan.md` in one RFC — the user's explicit
    choice, after being told this is the first fork in the continuation with zero prior art
    anywhere in EKOS (unlike RFC 0047-0049, each a small extension of something that already
    existed). New crate `ekos-simulation`: a closed 12-action vocabulary (`ActionKind`, no
    `Custom()` escape hatch — a scope decision, not a taxonomy) with structural validation plus one
    real precondition (`FormAlliance` requires `Trusts` value `> 0.4`, the source document's own
    worked example); a provider-independent `DecisionEngine` trait (mirrors `LlmProvider`'s shape)
    with two deterministic reference engines (`AlwaysDoNothing`, `RuleBasedAgent` — no LLM call
    anywhere in this crate); a round-based `Simulation::run_round` implementing the full
    observe/decide/validate/resolve/execute/persist/update-world/update-memory lifecycle, reusing
    RFC 0048/0049's `Runtime::agent_observation`/`build_world` for every read and writing through
    `KnowledgeStore` directly (not `Runtime`, which stays read-only per RFC 0005 — unchanged by
    this RFC). See `ekos/docs/rfcs/0050-decision-action-simulation-engine.md` and `devlog_50.md`.
  - *Output:* `crates/simulation/` (new workspace member): `action.rs`, `decision.rs`,
    `simulation.rs`, `lib.rs`; `crates/simulation/tests/simulation_fixture.rs` (new, self-contained
    3-agent integration test, both ledger backends).
  - *Status:* Done. The RFC's original Testing section assumed `crates/simulation`'s test could
    "reuse" `runtime/tests/graph_layer_fixture.rs`'s fixture loader — not expressible in Rust
    (a crate's `tests/` code isn't part of its public API, and `ekos-simulation` depends on
    `ekos-runtime`, not the reverse). Caught while writing the test; `simulation_fixture.rs` ships
    its own small fixture instead, and the RFC's Testing/Acceptance-Criteria sections were
    corrected to match.
  - *Test/Validate:* 11 new unit tests (`ekos-simulation`) plus 3 new integration tests (one round
    end-to-end on both backends, plus a same-starting-state determinism check); full workspace
    `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* Phase 8
    (Parallel Agent Execution — this RFC's ordering already produces the same order-independent
    semantics Phase 8 wants); Phase 9 (Conflict Resolution: priority rules, resource constraints,
    `--seed` — nothing in this loop is stochastic yet); any Phase 10+ work (scenarios, replay,
    metrics, turning points, reports, Monte Carlo, counterfactuals, web UI, video); an LLM-backed
    `DecisionEngine`; per-kind action effects beyond `FormAlliance`'s one worked example; an
    `ekos simulate` CLI command; any new `KnowledgeStore` trait methods.

- [x] **RFC 0051 — Scenario Definition**
  - *What:* Phase 10 of `EKOS_World_Engine_Development_Plan.md` — the user's explicit choice over
    deepening the engine further (Phase 9 Conflict Resolution), specifically to close a gap named
    three RFCs running: nothing built in RFC 0047-0050 was runnable by anyone who wasn't editing
    this codebase. `AgentDefinition`/`ScenarioDefinition` YAML schemas (source document §9.1/§15),
    reusing every RFC 0049/0050 convention unmodified; a two-pass `load_scenario`/
    `load_scenario_from_path` loader resolving scenario-local name references (with a fallback to
    existing-ledger-id resolution); a new `ekos simulate <scenario.yaml>` CLI command. One
    safety-relevant decision shaped the RFC: `ekos simulate` writes to a dedicated
    `.ekos/simulations/<scenario-id>/ledger.db` by default, never the real workspace ledger — the
    ledger has no delete/tombstone mechanism anywhere in this codebase (RFC 0043), so fictional
    simulation entities must not become permanent neighbors of real compiled knowledge.
    `--ledger <path>` opts back in explicitly. See
    `ekos/docs/rfcs/0051-scenario-definition.md` and `devlog_51.md`.
  - *Output:* `crates/simulation/src/scenario.rs` (new), `crates/simulation/src/action.rs`
    (`ActionKind::all()`), `crates/simulation/tests/scenario_fixture.rs` (new),
    `crates/cli/src/commands/simulate.rs` (new), `bin/ekos.rs` (`Commands::Simulate`).
  - *Status:* Done. Found and fixed a real gotcha while writing this RFC's own test fixture:
    `RuleBasedAgent`'s `support:<name>`/`oppose:<name>` goal convention matches a target's `name`
    field exactly and case-sensitively, distinct from a scenario's own (often differently-cased)
    lowercase reference id — silently produced `DoNothing` with no error the first time the test
    fixture mismatched case. Fixed the test data and strengthened `RuleBasedAgent`'s own doc
    comment so a scenario author hits documentation, not silent confusion. Also fixed a
    `clippy::large_enum_variant` on `AgentRef` by boxing the inline variant.
  - *Test/Validate:* 12 new unit tests (`scenario.rs`) plus 3 new integration tests (multi-file
    scenario end-to-end, inline agents, unknown-reference error path); a manual CLI smoke test
    against a real 3-file scenario confirming both the decisions produced and that only
    `.ekos/simulations/<id>/ledger.db` was created (never `.ekos/ledger/`); full workspace
    `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:*
    `world.sources` document ingestion (scenario `knowledge:` references stay scoped to
    scenario-local names, a minimal scenario-authored `events:` section, or existing ledger ids);
    Phase 11 (Virtual Social Environment); `--seed`-driven randomness (parses, prints a visible
    no-op notice); per-agent decision-engine selection in YAML (every agent gets `RuleBasedAgent`);
    scenario linting beyond structural/reference errors; a scenario ledger cleanup command.

- [x] **RFC 0052 — Conflict Resolution**
  - *What:* Phase 9 of `EKOS_World_Engine_Development_Plan.md` — the user's explicit choice over
    Phase 11 (Virtual Social Environment) or `world.sources` document ingestion, closing a gap RFC
    0050 named twice: `SimulationConfig` had no seed, and "resolve conflicts" was a documented
    no-op. Tracing the source document's own worked example (`Alice SUPPORT Bob` /
    `Charlie OPPOSE Bob`) through the actual engine found it produces no real collision under the
    current effect model (no shared mutation target) — so this RFC built the one genuine same-round
    collision the engine can currently produce instead: two agents racing for a shared, scarce
    `Custom("Channel")` `resources.capacity`. `SimulationConfig.seed`; priority ordering by
    `Decision.confidence` descending (reusing an existing, previously-unread field) with a seeded,
    reproducible tie-break for equal-confidence ties (the common case); opt-in per-agent
    `resources.energy` costs on every non-`DoNothing` action; `RoundResult.conflict_failures`,
    distinct from `validation_failures` (lost a same-round race vs. was never reasonable);
    `ekos simulate --seed`. See `ekos/docs/rfcs/0052-conflict-resolution.md` and `devlog_52.md`.
  - *Output:* `crates/simulation/src/simulation.rs` (seeded ordering, resource consumption,
    conflict detection), `crates/simulation/src/scenario.rs` (seed wiring),
    `crates/simulation/tests/conflict_fixture.rs` (new), `crates/cli/src/commands/simulate.rs`
    (`--seed`), `bin/ekos.rs` (`Commands::Simulate.seed`).
  - *Status:* Done. Verified live with `ekos simulate scenario.yaml --seed 99` (prints
    `Seed:     99`, runs normally). All 25 pre-RFC-0052 tests continue to pass unmodified — resource
    checks are opt-in (`NoSuchResource` when a `resources` key is absent), so no existing fixture's
    behavior changed; only the two `SimulationConfig` struct literals needed a mechanical `seed`
    field added.
  - *Test/Validate:* 10 new unit tests (`simulation.rs`: priority ordering determinism/tie-break/
    round-variance, `try_consume_resource`'s three outcomes) plus 3 new integration tests
    (`conflict_fixture.rs`: exactly-one-winner, same-seed-same-winner, different-seeds-can-differ —
    the last two seed values, 1 and 2, empirically confirmed to differ, not guessed); full workspace
    `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:*
    per-action-kind differentiated resource costs (one uniform constant for all 11 non-`DoNothing`
    kinds); YAML-authorable costs; richer conflict rules beyond the one worked shared-capacity
    example; Phase 8 Parallel Agent Execution; any randomness in `DecisionEngine` behavior itself
    (the seed governs only tie-break ordering, never what an agent decides); a relationship effect
    for `Support`/`Oppose` (confirmed, not built, that the source document's own literal example
    doesn't need one under the current effect model).

- [x] **RFC 0053 — Virtual Social Environment**
  - *What:* Phase 11 of `EKOS_World_Engine_Development_Plan.md` — the user's explicit next step
    ("go next phase 11"). A `VirtualForum` (`create_channel`/`publish_message`/`like`/`follow`/
    `share`/`read_messages`) built as a direct API over `&dyn KnowledgeStore`, deliberately without
    reopening RFC 0050's closed, escape-hatch-free `ActionKind` vocabulary: checked each of the
    source document's seven capabilities structurally before designing and found none actually
    needs a 13th action kind — `reply` is a message with a parent pointer (`Action.reply_to`,
    additive, not a new kind); `like`/`follow`/`share` are relationship-shaped social facts
    (`Custom("Likes")`/`Custom("Follows")`/`Custom("Shares")`), the same posture RFC 0049 gave
    `Knows`. `read_messages` needed a new `Custom("PostedIn")` relationship index (message event →
    channel) because `KnowledgeStore` has no bulk "every event" query — confirmed by re-reading the
    trait before assuming otherwise — reusing the same "a relationship can point at an event"
    pattern RFC 0049's `Knows` edges already established. See
    `ekos/docs/rfcs/0053-virtual-social-environment.md` and `devlog_53.md`.
  - *Output:* `crates/simulation/src/action.rs` (`Action.reply_to`), `crates/simulation/src/
    forum.rs` (new: `VirtualForum`, `ForumError`), `crates/simulation/src/simulation.rs`
    (`try_consume_resource` made `pub(crate)`, `PostedIn` indexing wired into the round-based
    `PostMessage` path), `crates/simulation/tests/forum_fixture.rs` (new).
  - *Status:* Done. The source document's own worked loop (§16: Alice posts → Bob observes → Bob
    decides → Bob replies) runs end-to-end through the real, unmodified Decision/Action/Simulation
    Engine — Bob's "observing" Alice's post is exactly RFC 0050's existing public-action `Knows`
    fanout, no forum-specific observation logic added.
  - *Test/Validate:* 5 new unit tests (`forum.rs`: channel creation, capacity + indexing, non-
    channel rejection, like/follow/share idempotency, read-order/scoping) plus 1 new integration
    test (`forum_fixture.rs`: the full two-round post-observe-decide-reply loop, plus a
    direct-API-seeded third message proving `read_messages` sees both origin paths against the
    same channel); full workspace `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* round-based
    `Like`/`Follow`/`Share` actions (`ActionKind` unchanged at exactly 12 variants — reaffirmed,
    not reopened); any real platform (X/Reddit) integration, per the source document's own
    instruction; a nested-thread-reconstruction helper (`reply_to` is a flat pointer only); any new
    `KnowledgeStore` trait method; moderation/rate-limiting semantics.

- [x] **RFC 0054 — Event Store (closing Phase 12) and Simulation Replay (Phase 13)**
  - *What:* The user's chosen path after RFC 0053: close Phase 12 honestly, then build Phase 13 on
    top of it. Phase 12 turned out almost entirely satisfied already by the existing
    `ActionExecuted` event shape (id/round/timestamp/actor/action/target/content); the one real gap,
    `observed_by`, closed as a derived query (`observed_by()`) over existing `Knows` edges, not new
    storage. A durable per-ledger `SimulationLog` (`Custom("LoggedIn")` indexing every executed
    action, all 12 kinds including `DoNothing`) was the real, necessary prerequisite Phase 13
    needed — `RoundResult` only ever existed in memory before this, gone once the process exited.
    `Replay` (`open`/`rounds`/`events_in_round`/`jump_to`/`inspect_agent`/`inspect_graph`/
    `observed_by`) reuses RFC 0048/0049's point-in-time reconstruction machinery entirely, adding
    only the "which timestamp is which round" lookup nothing could answer before. New
    `ekos replay <scenario.yaml> [--round N]` CLI command, read-only by construction. See
    `ekos/docs/rfcs/0054-event-store-and-replay.md` and `devlog_54.md`.
  - *Output:* `crates/simulation/src/simulation.rs` (log indexing, `observed_by`),
    `crates/simulation/src/replay.rs` (new), `crates/simulation/tests/replay_fixture.rs` (new),
    `crates/cli/src/commands/replay.rs` (new). Plus, outside the original plan: `crates/ledger/
    src/lib.rs` and `crates/ledger/src/fact_ledger.rs`.
  - *Status:* Done. Found and fixed a real, pre-existing bug in **both** ledger backends while
    writing `Replay`'s own historical-reconstruction test: `relationships_at` (SQLite and
    `FactLedger` alike) only ever reconstructed a relationship's *current* version filtered by
    timestamp, never a genuinely historical one — a documented RFC 0011 limitation, "kept for
    parity" between backends rather than fixed, that nothing before this RFC happened to query in a
    way that exposed it (needs a relationship updated more than once, queried at a point in time
    before its current version). Fixed both backends to match `object_at`'s already-correct
    per-version reconstruction pattern. Also found and corrected a smaller assumption in this RFC's
    own first test draft: `jump_to(round)` resolves to that round's *pre-round* snapshot (matching
    `Simulation::run_round`'s own Observe-step invariant), not a post-round one — doc comments
    updated to state this explicitly.
  - *Test/Validate:* 2 new unit tests (`simulation.rs`: log idempotency, `observed_by` regression
    against RFC 0050's own visibility fanout) plus 4 new unit tests (`replay.rs`) plus 2 new
    integration tests (`replay_fixture.rs`, both ledger backends) plus 2 new regression tests
    directly in `ekos-ledger` (one per backend) pinning the `relationships_at` fix; a live CLI check
    confirming `ekos replay` left the scenario ledger's entry count unchanged (21 before, 21 after);
    full workspace `cargo build/test/clippy/fmt` clean (91 passing test-result blocks).
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:* an
    interactive replay session (`start`/`pause`/`next round` as literal REPL commands — `Replay`'s
    methods are the primitives such a UI would be built from, not the UI); `observed_by` baked into
    the event payload (derived query only); metrics, turning-point detection, or report generation
    (Phases 14-16); video/report rendering of a replay.

- [x] **RFC 0055 — `world.sources` Document Ingestion**
  - *What:* The user's explicit choice, closing the one remaining named fork from RFC 0051: real
    documents seeding a scenario's starting world, instead of only hand-authored `events:` YAML.
    The first RFC in this continuation to reach outside the graph/simulation layer into the real
    compiler pipeline — `ScenarioDefinition.world.sources` wires the actual `ekos-plugin-localdocs`
    connector and `LocalDocAnalyzerPass` (pure structural, no LLM, confirmed by its own module doc)
    into scenario loading, scoped to exactly one connector and one pass, not the full `ekos build`/
    `ekos recover` machinery (SQL/Git/GitHub/Confluence/crypto observers, dialect registries,
    fingerprint caching, `PassManager` DAG scheduling — none of it wired). RFC 0043's redaction
    baseline applies at this entry point with the same choke-point treatment `build.rs` already
    gives every observer artifact. Ingested `Document`/`Section`/`Table` objects join the scenario's
    existing name registry (RFC 0051) by their own path-derived names, so an agent's `knowledge:`
    can reference `world.sources: [reports/report_01.md]` by that same string. See
    `ekos/docs/rfcs/0055-world-sources-document-ingestion.md` and `devlog_55.md`.
  - *Output:* `crates/simulation/src/ingest.rs` (new), `crates/simulation/src/scenario.rs`
    (`WorldDefinition`, `load_scenario`'s `world_objects` parameter), 6 new Cargo dependencies.
  - *Status:* Done. Found and fixed two real issues along the way, neither caught by the first
    green test run: (1) `LocalDocsObserver::scan` computes each artifact's path via
    `strip_prefix(root)`, so pointing `ScanContext` at a single source file directly (the natural
    first design) would have silently produced an empty document name — caught by reading the
    connector's own scan loop before writing ingestion code, fixed by scanning the scenario
    directory once and filtering to the exact requested allowlist. (2) A genuine runtime-nesting
    bug: `ingest_sources`'s original sync-to-async bridge unconditionally built a fresh Tokio
    runtime and called `block_on`, which works from a plain `#[test]` fn (no runtime active) but
    panics ("Cannot start a runtime from within a runtime") when called from `ekos simulate`'s own
    `#[tokio::main]` entry point — invisible to every automated test, since none of them run inside
    an active Tokio runtime; only found by actually running the CLI by hand. Fixed by branching on
    `tokio::runtime::Handle::try_current()`, using `tokio::task::block_in_place` when already inside
    a runtime.
  - *Test/Validate:* 4 new unit tests (`ingest.rs`: real markdown ingestion, missing-source error,
    allowlist exactness, redaction) plus 1 new end-to-end integration test (`scenario_fixture.rs`);
    live-verified against the real `ekos simulate` CLI command after the runtime fix (log line
    confirmed `objects=2 edges=1` real ingestion output); full workspace
    `cargo build/test/clippy/fmt` clean.
  - *Explicitly not done, per the RFC's own Non-goals and the user's confirmed scope:*
    `DocumentSemanticsAnalyzerPass` (LLM-based Concept extraction — real, deferred, opt-in the same
    way it already is upstream); any observer besides `localdocs`; dialect registries, fingerprint
    caching, `PassManager` DAG scheduling; workspace `[security]` redaction extensions (built-in
    baseline only); incremental/cached re-ingestion (every scenario load re-runs the pipeline
    fresh, matching RFC 0051's existing posture for agents/relationships).

- [x] **RFC 0056 — ClickHouse Connector: Compiled Metadata + Live NL-to-SQL Query Engine**
  - *What:* User request: EKOS+AI answering natural-language questions with an LLM-built SQL query
    run live against ClickHouse, grounded in EKOS's own compiled metadata. Checked against EKOS's
    own stated invariant ("AI systems consume knowledge through the Runtime only... they never
    touch raw enterprise systems directly") before designing — no MCP tool, `AiRuntime`, or
    connector in this codebase had ever crossed that line before. Split into two stages: Stage 1
    (`ekos-plugin-clickhouse` + `ClickHouseAnalyzerPass`) compiles ClickHouse table/column metadata
    into real `ObjectKind::Table` KIR objects — closing the exact `build.rs`/`recover.rs` wiring gap
    the RFC 0012 Snowflake/Oracle scaffolds never closed — with zero invariant risk. Stage 2
    (`ekos-clickhouse-query`) is the new auxiliary crate that actually crosses the line: a
    six-stage question -> compiled-schema-context -> LLM-built SQL -> SELECT-only validation
    (`ekos-plugin-sql-dialect-clickhouse`, wrapping the real `sqlparser::dialect::ClickHouseDialect`)
    -> live execution -> redacted, audited dataset pipeline. Exposed via `ekos clickhouse ask`
    (always available) and a gated `ekos_clickhouse_query` MCP tool (off by default, only listed
    once `[clickhouse].enable-mcp-query = true` is set in `ekos.toml`). See
    `ekos/docs/rfcs/0056-clickhouse-connector.md` and `devlog_56.md`.
  - *Output:* New crates `plugins/clickhouse`, `plugins/sql-dialect-clickhouse`,
    `crates/clickhouse-query`; `crates/recovery/src/clickhouse_analyzer.rs`; CLI/MCP wiring;
    `[clickhouse]` config section.
  - *Status:* Done. The key design decision — reusing `ObjectKind::Table` instead of a new
    `Custom("ClickHouseTable")` kind — was found by reading `identity::structural_score`'s actual
    comparison logic before designing: it already compares same-kind objects' `columns` property
    via Jaccard overlap, so reusing `Table` gets real cross-system identity resolution for free
    instead of needing the same blanket-exclusion treatment `Section`/`TransformNode`/etc. needed.
    The MCP tool's sync-to-async bridge reused RFC 0055's exact `Handle::try_current()` +
    `block_in_place` pattern (`ekos mcp serve`'s stdio loop runs inside `#[tokio::main]`, never
    spawned onto its own task) — recognized immediately from the prior devlog rather than
    rediscovered by a live panic.
  - *Test/Validate:* 60+ new tests across the new/touched crates (plugin: 6, dialect: 4, analyzer:
    4, clickhouse-query: 16, config: 2, mcp gating: 3, plus existing-suite regressions), all
    passing; full workspace `cargo build/test/clippy/fmt` clean, including the separate
    `benchmark/` and `tests/integration/` workspaces. **Live verification against a real
    ClickHouse instance done in a follow-up session** (the one acceptance criterion left open
    above): a dedicated `clickhouse/clickhouse-server:24-alpine` container, seeded with real
    tables/rows, exercised end to end — `build`/`recover`/`resolve`/`compile`/`commit` correctly
    compiled both tables with correct columns/evidence and made them `ekos query find`-able;
    `ekos clickhouse ask` (local Ollama `qwen2.5:1.5b`) answered single-table questions correctly
    against the seed data; a weak-model multi-table join hallucination was cleanly rejected by
    ClickHouse and surfaced as a pipeline error rather than a crash; the audit trail showed exactly
    one ledger Event/Evidence pair per successful query and none for failed ones; the MCP gate was
    confirmed in both directions over a real stdio JSON-RPC session (tool listed+callable with
    `enable-mcp-query = true`, absent+rejected-by-name otherwise). See
    `ekos/docs/rfcs/0056-clickhouse-connector.md`'s now-checked Acceptance Criteria.
  - *Explicitly not done, per the RFC's own Non-goals:* write access to ClickHouse; cross-source
    joins in one live query; result streaming/pagination beyond a `LIMIT` cap; a multi-turn
    clarification loop; automatic row-level ledgering; LLM-based business-meaning enrichment of
    ClickHouse table/column names (the `sql_analyzer.rs`-style optional second stage).

- [x] **RFC 0057 — ClickHouse Dialect: Preprocess `CODEC(...)` Before Parsing**
  - *What:* Found live while using EKOS to document a real, unmodified open-source repo's
    (`analytics/`, Plausible Analytics) ClickHouse component for a user: `ekos recover`'s
    `SqlAnalyzerPass`/`SqlTransformAnalyzerPass`, routed to the `"clickhouse"` dialect (RFC 0031),
    failed whole-file on `priv/ingest_repo/structure.sql` — `sql parser error: Expected: ',' or
    ')' after column definition, found: CODEC`. Ruled out a config/stale-binary explanation first
    (a genuinely separate, real bug: `target/release/ekos` predated RFC 0056's dialect
    registration, fixed by rebuilding) before confirming the real root cause by reading
    `sqlparser`'s own source: `CODEC(...)` (ClickHouse's per-column compression clause, used on
    most columns of most real MergeTree tables) has zero support anywhere in the pinned
    `sqlparser = "0.53"` — `MATERIALIZED`/`ALIAS`/`EPHEMERAL` are real ClickHouse-specific column
    options in `parse_optional_column_option`, but `CODEC` was never added, confirmed by a
    zero-hit grep across the whole vendored crate and cross-checked against the current published
    API docs (still no `Codec` variant on `ColumnOption`) — a real, still-open upstream gap, not
    something a version bump would fix.
  - *Output:* `ClickHouseDialectParser::preprocess` (`plugins/sql-dialect-clickhouse/src/lib.rs`)
    now strips well-formed `CODEC(...)` clauses — quote-aware (single-quoted strings with
    backslash-escape, backtick identifiers) and balanced-paren-aware (handles nested forms like
    `CODEC(ZSTD(3))` and multi-arg `CODEC(Delta(4), LZ4)`) — before the SQL reaches `sqlparser`,
    the same architectural slot `MySqlDialectParser` already uses for `DELIMITER` stripping. No new
    dependency (hand-written scanner, matching the `MySqlDialectParser` precedent rather than
    pulling in `regex` for one clause).
  - *Status:* Done for its stated scope. 11 tests (6 new preprocessing cases + a regression test
    using a real excerpt from `analytics/priv/ingest_repo/structure.sql`), full workspace
    `cargo build/test/clippy/fmt` clean. **Live-verified, partially**: rebuilding and rerunning
    `ekos recover` against the real `analytics/` repo confirmed the CODEC failure is gone — the
    reported error moved from line 7 (`CODEC`) to line 49 (`INDEX minmax_timestamp timestamp TYPE
    minmax GRANULARITY 1`, a table-level secondary-index definition — a separate, unrelated gap).
    **`structure.sql` still does not produce `Table`/`Column` KIR objects** — `sqlparser`'s
    `ClickHouseDialect` support for `CREATE TABLE` turned out to be narrower than one clause:
    `INDEX ... TYPE ... GRANULARITY`, `PARTITION BY` (confirmed gated to `BigQueryDialect |
    PostgreSqlDialect | GenericDialect`, ClickHouse excluded, `parser/mod.rs:6236`), and `SETTINGS`
    (no `CREATE TABLE` handling anywhere in the crate) are all still unsupported. Reported to the
    user rather than silently expanded into a much larger effort — see `ekos/docs/rfcs/0057-clickhouse-codec-preprocessing.md`'s Acceptance Criteria for the full accounting.
  - *Explicitly not done, per the RFC's own Non-goals:* forking/patching `sqlparser`; filing the
    real fix upstream (worth doing separately, not controlled by this codebase's timeline);
    modeling codec choice in the KIR (Stage 1's `properties["columns"]` never captured it either,
    even from live introspection); the `INDEX`/`PARTITION BY`/`SETTINGS` gaps found alongside this
    one, deliberately left for their own RFC(s) if the user wants that follow-on work.
    **Closed by RFC 0058 below, the same session.**

- [x] **RFC 0058 — ClickHouse Dialect: Preprocess `INDEX`/`PARTITION BY`/`SAMPLE BY`/`SETTINGS`/`CREATE DICTIONARY`**
  - *What:* User asked to close the `INDEX`/`PARTITION BY`/`SETTINGS` gaps RFC 0057 found and
    reported rather than fixed. Investigating fully before writing code (per the mandated
    workflow) turned up two more gaps in the same file, not named by the user but necessary to
    actually reach "the file parses": `SAMPLE BY` (`Keyword::SAMPLE` doesn't exist anywhere in
    `sqlparser`'s keyword table) and `CREATE DICTIONARY` (an entirely different statement type
    `sqlparser` has zero grammar for — confirmed by a zero-hit `DICTIONARY` grep across the whole
    crate). Folded both in rather than reporting yet another partial fix: `SqlAnalyzerPass` parses
    an entire file in one `Parser::parse_sql` call and discards every table in it if *any*
    statement anywhere fails — stopping at the three named gaps would still have left the real
    file (two `CREATE DICTIONARY` statements, `SAMPLE BY` on both event tables) unparseable, which
    is what "close the gap" actually means operationally.
  - *Output:* Four new functions in `plugins/sql-dialect-clickhouse/src/lib.rs`, chained after RFC
    0057's `strip_codec_clauses` in a new `preprocess_clickhouse_ddl` orchestrator:
    `strip_index_clauses` (removes `INDEX <name> <expr> TYPE <type> GRANULARITY <n>` from the
    column list, plus one adjacent comma so the list stays well-formed); `strip_keyword_expr_clause`
    (a single reusable primitive — not three copies — for `<keyword> [<keyword2>] <expr>` clauses
    terminated by a caller-supplied keyword list, applied to `PARTITION BY`, `SAMPLE BY`, and bare
    `SETTINGS`); `strip_create_dictionary_statements` (removes whole `CREATE DICTIONARY ... ;`
    statements — dictionaries were never modeled in the KIR even by RFC 0056 Stage 1's live
    introspection, so nothing already captured is lost).
  - *Status:* Done, and this time fully live-verified, not partially. 24 tests total in the crate
    (16 new), including the strongest regression available: the entire, unmodified real
    `analytics/priv/ingest_repo/structure.sql` embedded as a fixture
    (`plugins/sql-dialect-clickhouse/tests/fixtures/analytics-structure.sql`), asserted to parse
    into exactly 15 `CREATE TABLE` statements. Full workspace `cargo build/test/clippy/fmt` clean.
    **Live**: rebuilt `target/release/ekos`, reran the full pipeline against `analytics/`.
    `sql-analyzer` reported `objects=15 relationships=0` with zero parse warnings (previously
    `falling back to empty graph`). `ekos query find`/`query object` confirmed real
    `plausible_events_db.sessions_v2`/`events_v2` `Table` objects with all 43 real columns,
    correct types (`LowCardinality(FixedString(2))`, `Array(STRING)` for the `entry_meta.key`/
    `.value` pair, every `ALIAS` column), and 100%-confidence Evidence citing
    `priv/ingest_repo/structure.sql`.
  - *Explicitly not done, per the RFC's own Non-goals:* modeling `INDEX`/`PARTITION
    BY`/`SAMPLE BY`/`SETTINGS`/dictionaries in the KIR (same "nothing already captured is lost"
    reasoning as RFC 0057's `CODEC`); a general ClickHouse-DDL-completeness guarantee (this closes
    every gap the one real file that motivated it actually hits, not every possible ClickHouse
    construct); fixing the upstream `sqlparser` crate itself.

- [x] **`crates/identity`'s `DefaultResolver` over-merges real ClickHouse `imported_*` tables sharing a common base schema — confirmed not `Table`-specific (devlog_60), fixed by RFC 0060 (devlog_61)**
  - *Update, devlog_60:* A full cold whole-repo run against the same `analytics/` workspace shows
    the same 0.85-threshold mechanism hits `Person` and `Document` objects too, not just `Table` —
    a real contributor (`Niklaas Baudet von Gersdorff`, 1 real commit, confirmed via `git log
    --author` to be a genuinely different person from `Niklas Hambüchen`) was merged away and is
    now unfindable under his own name; separately, 27 unrelated documents (real project docs plus
    unrelated test fixtures) merged into one identity at confidence 0.98, the worst single proposal
    seen so far. RFC 0029's separately-coded cross-system resolver (`crates/identity/src/cross_system.rs`)
    independently produced the same class of false positive (`sessions_v2` SameAs `imported_visitors`),
    confirmed and rejected live via the `ekos_identity_review` MCP tool. This is now three
    confirmations of one underlying design gap (the 0.85 default threshold, no per-kind stricter
    override outside `Concept`), not three separate bugs. See `devlog_60.md`.
  - *What:* Found re-analyzing `analytics/` after RFC 0057/0058 fixed ClickHouse DDL parsing —
    the first time real ClickHouse `Table` objects with real `properties["columns"]` existed for
    `crates/identity` to compare. `ekos resolve` merged 6 genuinely distinct tables
    (`imported_visitors`, `imported_operating_systems`, `imported_exit_pages`,
    `imported_entry_pages`, `imported_devices`, `imported_browsers`) into one identity at
    confidence 0.93. Root cause read directly from `crates/identity/src/lib.rs`: `combined = 0.7 *
    name_similarity + 0.3 * structural_score` (`lib.rs:172`) against a default `merge_threshold` of
    `0.85` (`lib.rs:121`), no per-kind override for `Table` (only `Concept` gets `0.95`). All six
    tables share both a name prefix (`imported_*`, high Jaro-Winkler) and a common 8-column
    "spine" (`site_id, date, visitors, visits, visit_duration, bounces, import_id, pageviews`) —
    the *opposite* shape from `structural_score`'s own documented motivating case (`Employees` vs.
    `EmployeeTerritories`: near-zero column overlap despite name similarity). Confirmed real, not
    cosmetic: `ekos query object` on the surviving identity shows only `imported_visitors`'s own 8
    columns and 1 evidence entry — the other 5 tables' distinguishing columns
    (`operating_system`/`exit_page`/`entry_page`/`device`/`browser`) and evidence are gone from
    that identity entirely.
  - *Status:* **Fixed by RFC 0060** — `DEFAULT_MERGE_THRESHOLD` raised 0.85→0.90 (verified against
    17 real pairs read from `analytics/`, not guessed) plus `name_for_similarity` stripping
    `Table`'s schema/database qualifier before comparison (the qualifier was independently
    inflating Jaro-Winkler for every table in the same source). Live-verified: `ekos resolve`
    merge proposals on the real repo dropped from 19 to 8; `imported_browsers` and `Niklaas Baudet
    von Gersdorff` are both directly queryable again under their own names. **Not a complete fix**
    — 3 of the 17 known-wrong pairs and two `Document` over-merge clusters still incorrectly merge
    (documented honestly in the RFC and `DEFAULT_MERGE_THRESHOLD`'s doc comment); the residual
    cases are exactly the class of judgment call RFC 0029's cross-system review flow already
    exists for same-source merges don't yet have. See `ekos/docs/rfcs/0060-identity-resolution-merge-threshold.md`
    and `devlog_61.md`.
  - *Deck:* `docs/presentations/analytics-clickhouse-after.html` documents the original finding
    with real, unedited transcripts; `docs/presentations/analytics-full-loop.html` (devlog_60)
    documents the Person/Document/cross-system confirmations; the fix and live re-verification are
    in `devlog_61.md`.

- [x] **Postgres dialect: `sqlparser` fails whole-file on a real `IDENTITY ... INCREMENT BY` clause — fixed by RFC 0059 (devlog_61)**
  - *What:* Found running the full pipeline cold against `analytics/`'s actual Postgres application
    schema (`priv/repo/structure.sql`, not the ClickHouse `priv/ingest_repo/structure.sql` RFC
    0057/0058 already fixed) — `sql-analyzer` fails whole-file: `sql parser error: Expected: end of
    statement, found: INCREMENT at Line: 116`. `sql-transform-analyzer` degrades to per-statement
    fallback and maps only 1 of 1,282 statements (0.078% coverage). Unrelated to RFC 0057/0058 (a
    different dialect crate, a different clause) and not previously known — this is the first time
    this specific file was recovered against a rebuilt binary with a clean cache. Right now EKOS has
    no structured knowledge of this real repo's actual Postgres schema (`sites`, `api_keys`, and
    every other core application table).
  - *Status:* **Fixed by RFC 0059** — three preprocessing passes added to
    `PostgresDialectParser` (`plugins/sql-dialect-postgres`): whole-statement stripping for
    `CREATE`/`ALTER SEQUENCE` (a real, still-open upstream `sqlparser` clause-ordering bug, not a
    missing grammar rule; sequences were never modeled in the KIR anyway), and two
    information-preserving keyword/clause strips (`UNLOGGED`, `NOT VALID`) found investigating the
    same file, that keep the surrounding `CREATE TABLE`/`ALTER TABLE` statement's real content
    intact rather than dropping it wholesale. Live-verified: `sql-analyzer` now recovers 42 real
    `Table` objects from this file (was 0); `ekos query find "public.sites"` and `"api_keys"` now
    return real compiled `Table` objects. See
    `ekos/docs/rfcs/0059-postgres-sequence-and-ddl-preprocessing.md` and `devlog_61.md`.

- [x] **`ekos ask` retrieval is brittle to full-sentence natural-language phrasing — fixed by RFC 0061 (devlog_61)**
  - *What:* Found testing `ekos ask` against `analytics/`'s compiled ledger — `gather_context`
    (`crates/runtime/src/ai.rs:131`) passes the entire question string verbatim into
    `Runtime::find_objects()`, with no keyword extraction. Full-sentence questions ("Who are the top
    contributors to this repository by commit count?", "Who is Niklas Hambüchen and what did they
    contribute?", "What is Plausible Analytics and how does it track visitors without cookies?")
    consistently retrieved zero context, even though every underlying object is trivially findable
    via `ekos query find` or the `ekos_search` MCP tool using 2-3 keywords (MCP's own tool
    description for `ekos_search` already says so). Reformulating as bare names/keywords
    consistently succeeded.
  - *Status:* **Fixed by RFC 0061** — `AiRuntime::search_for_question` extracts keywords
    (stopword/punctuation-stripped, split on `_` matching FTS5's own tokenizer) and tries an AND
    query for precision, falling back to OR for recall, falling back to the original raw question
    as a last resort. Live-verified: "Who is Niklas Hambüchen and what did they contribute to this
    repository?" now correctly retrieves and answers from real evidence (previously empty).
    **Not fully fixed:** the related `README.md`-ambiguous-filename ranking issue found alongside
    this (a different root cause — relevance ranking, not phrase-escaping) remains open, and
    genuinely aggregate questions ("top contributors by commit count") still correctly retrieve
    nothing, since no keyword search can satisfy them — that class of question needs `ekos_ekl`,
    not `ekos_search`/`ask`. See `ekos/docs/rfcs/0061-ai-runtime-question-keyword-extraction.md`
    and `devlog_61.md`.

- [x] **Publish a first benchmark number — tokens vs. raw grep, real repo**
  - *What:* Every comparable tool in this space (codegraph, codebase-memory-mcp, codemap,
    CoreStory, GitNexus, Code Grapher, KiroGraph, Graphify, Aegis) leads with a published metric;
    EKOS had none. Built a real, reproducible benchmark against `analytics/` (the same real repo
    the full-loop case study uses): two real questions, answered from raw source (three grep
    tiers: best-case targeted, realistic repo-wide, naive full-file-read) vs. from the compiled
    ledger over real MCP calls (`ekos_search` + `ekos_state`, `ekos_ekl`), both sides counted with
    `tiktoken`'s `cl100k_base` encoding — a standard reference tokenizer, not a hand-rolled
    words/4 estimate.
  - *Result:* 67.5-93.4% fewer tokens than the realistic/naive grep tiers across both questions.
    **One honest exception, included rather than hidden:** the best-case tier (agent already knows
    the exact file and line before searching) costs 9.7× *fewer* tokens than EKOS — grep wins when
    it doesn't need to search at all, which isn't a realistic starting condition for "what does
    this table contain?" No comparison against any named competitor's own numbers is claimed —
    none were reproduced or available to test against.
  - *Output:* `docs/presentations/token-benchmark.html` (new deck, same format/convention as every
    other presentation in this repo), backed by real command transcripts, real MCP JSON-RPC
    responses, and the exact token-counting script used, all under
    `docs/presentations/examples/token-benchmark/`. Linked from the site hero (above the fold),
    the "Proven, not promised" stat-grid, `docs/presentations.html`, and `README.md`'s intro.
  - *Status:* Done for this pass. Explicitly scoped as "rough, real, and reproducible," not a
    leaderboard claim — see the deck's own §06 for what it does and doesn't claim (single repo,
    two questions, no latency measurement, no named-competitor comparison). More questions, more
    repos, and a latency benchmark are natural follow-ons, not attempted here.

- [x] **Ship the GitHub connector live, end to end — RFC 0062**
  - *What:* Item 3 of the roadmap: ship one connector "beyond Git/code" against live, real data,
    not a mock. No account for Salesforce/SAP/Oracle/Fabric/Snowflake/Confluence/Jira, but a real
    authenticated `gh` CLI token was available — `ekos/plugins/github`'s `GitHubApiClient` was
    already real HTTP code, just never run live. Fixed two real gaps before running (bare `#N`
    issue references with no closing keyword weren't detected; `GitHubApiClient` had zero
    pagination, silently capped at GitHub's 30-item default), then ran live against
    `github.com/plausible/analytics` (1,600 real issues/PRs, ~23 minutes). That live run
    immediately surfaced a third, far more severe gap — the same `crates/identity` over-merge
    class RFC 0060 fixed for `Table`/`Person`/`Document`/`Pipeline` — collapsing **96% of the real
    items (1,533 of 1,600) into a single identity at confidence 1.00**, because every
    `Custom("Issue")`/`Custom("PullRequest")` object shares the long, uninformative
    `"{owner}/{repo}#{number}: "` name prefix.
  - *Result:* All three fixed the same session. `name_for_similarity` (RFC 0060's extension point)
    given a third case for `Issue`/`PullRequest`; the catastrophic 1,533-object group is gone.
    **Not a complete fix** — 1,439 real merge groups remain post-fix (largest 174), and the
    RFC's own originally-chosen demo PR (#5158) is one of them, its real evidence lost under a
    surviving sibling identity — reported honestly rather than quietly swapped for a
    cleaner-looking example. The published deck's positive chain uses a different real PR (#6421)
    that survived standalone, plus a single real search (`"google analytics import"`) that
    surfaces real external docs, real code, and real GitHub items together without hand-curation.
  - *Output:* `docs/presentations/github-live-cross-system.html`, backed by real transcripts under
    `docs/presentations/examples/github-live-cross-system/`; two real `plausible.io/docs` pages
    vendored as a second observed source (`analytics-docs/`, RFC 0044 multi-project support, no
    new code). 10 new tests (+1 behavior-changed) across `github_analyzer.rs`, `plugins/github`,
    and `crates/identity`.
  - *Status:* Done for this pass. See `ekos/docs/rfcs/0062-github-live-cross-system-verification.md`
    and `devlog_63.md` for the full accounting, including what's still open (the residual
    over-merge, no rate-limit backoff, no request concurrency, full-URL references undetected).

- [x] **Fix real gaps found in an independent Claude+EKOS session transcript**
  - *What:* Analyzed a separate Claude Code session's transcript running EKOS live against the same
    `analytics/` repo. Two real, confirmed gaps: a UTF-8 char-boundary panic in
    `statement_repair.rs`'s `starts_with_keyword()` (the other session's own uncommitted fix kept,
    given a regression test); `ekos resolve` unconditionally hard-stopping on any identity conflict
    with no way to proceed (added `--force`, verified against the real 230-conflict set from the
    global multi-project workspace). A third suspected gap — Postgres `CREATE TYPE ... AS ENUM`
    parsing — was investigated and found **not** to be real: `sqlparser` 0.53.0 already parses it
    correctly, confirmed by running the real statement directly, not just reading source. No code
    change for that one.
  - *Result:* `ekos resolve --force` lets conflicts be printed without blocking `compile`/`commit`;
    the panic fix now has real regression coverage. The dual-ledger confusion (local per-project
    `.ekos/` vs. the global shared workspace connected MCP tools actually query, with
    `ekos_search`/`ekos_ekl` silently returning empty results when a project isn't in the global
    config) is real but reported, not fixed this pass — a bigger design question than the other two.
  - *Output:* `devlog_64.md` has the full accounting, including why the ENUM "gap" turned out to be
    a false alarm.
  - *Status:* Done for this pass. No RFC (both fixes are small, well-scoped changes to existing
    internal helpers/CLI flags, not new capabilities).

- [x] **`ai.rs::extract_citations` can't distinguish "cited nothing" from "nothing to cite"**
  - *What:* Found live-testing RFC 0046 against real OpenAI responses (devlog_46): a
    successfully-parsed but empty `cited_evidence` array produced the same empty-diagnostics shape
    as a genuinely well-cited answer.
  - *Output:* Fixed (devlog_65): new `AI002` diagnostic, distinct from `AI001` (missing/malformed
    block), emitted whenever zero citations survive filtering (empty array, or every id unknown).
  - *Status:* Done — unit-tested (`crates/runtime/src/ai.rs`), full workspace gate green.

- [x] **`gather_context` doesn't bound request size against broad/hub-like search terms**
  - *What:* Found live-testing RFC 0046 (devlog_46): `AiRuntime::gather_context` capped seed-match
    count and hop depth, but not the size of what a single hop pulls in — real
    `context_length_exceeded`/`rate_limit_exceeded` provider failures on broad/hub search terms.
  - *Output:* Fixed (devlog_65): `AiRuntimeConfig::max_context_chars` (default 200k, configurable
    via `[ai].max-context-chars`), `gather_context` stops admitting objects once the budget is
    crossed (always keeping at least one), surfaced as a new `AI003` diagnostic.
  - *Status:* Done — unit-tested (hub-object repro, truncation + budget-respected cases), full
    workspace gate green.

- [x] **Evidence citations show absolute filesystem paths, not repo-relative ones** — root-caused
  and fixed 2026-08-31.
  - *What:* Found rehearsing the RFC 0045 demo end-to-end (Playwright screenshots, real `/ask`
    calls): EKOS-self's citations render clean (`TODO.md`), but `fd`'s render as the full
    workspace path (e.g. `/tmp/claude-.../scratchpad/demo-repo-spike/fd/./src/error.rs` instead of
    `src/error.rs`).
  - *Root cause:* `crates/cli/src/commands/build.rs`'s `File`-object evidence construction built
    `SourceLocation::file` from `base.join(rel_str)` — an absolute path — instead of the plain
    relative `rel_str` every other evidence-producing analyzer (`local_docs_analyzer.rs` included)
    already used. `local_docs_analyzer` reprocesses Markdown/PDF/etc. with its own, correctly
    relative evidence, which is why EKOS-self's citations (mostly `.md` files) looked clean while
    `fd`'s (a Rust codebase — no equivalent reprocessing pass for `.rs` source) exposed the bug:
    the *only* evidence a plain source file had was the base observer's absolute-path one.
    Live-reproduced exactly, down to the reported `/./` (a tiny scratch workspace nested under
    `/tmp`, real `ekos_state` MCP call showed `"path": ".../tinyproj/./src/error.rs"`), then fixed
    and re-verified the same way (`"path": "src/error.rs"`). New regression test
    `file_object_evidence_location_is_relative_not_absolute` builds in a deeply-nested tempdir (the
    real repro shape) and asserts the evidence path is relative and doesn't contain the workspace's
    absolute root.
  - *Output:* Fixed. A citation for any plain source file (not just Markdown/PDF/etc.) now renders
    the clean repo-relative path. The bug applied equally to every workspace, including EKOS-self —
    it just went unnoticed there because the citations that particular rehearsal happened to show
    were for Markdown files, always covered by `local_docs_analyzer`'s separate, always-correct
    evidence. No other call site changed — the fix is one field at the single place the absolute
    path was actually constructed.

- [x] **Identity-resolution over-merge — real hits found against `ripgrep`/`bat`** — the
  `Technology`/`Crate` half fixed at its real source, RFC 0078 / `devlog_81`; the `RustSymbol`/
  `Crate` half honestly re-scoped, still open.
  - *What was actually wrong:* not `identity`'s resolver — `crate_topology_analyzer.rs` fabricated
    a duplicate `Custom("Technology")` object whenever a real internal crate (`ignore`, `pcre2`,
    `bat` itself) was also depended on elsewhere in the same workspace by a bare version string
    instead of `path`/`workspace = true`. The resolver's `SameNameDifferentKind` conflict report
    was a correct read of bad upstream data, not a resolver bug.
  - *Fix:* check the dependency name against every already-known internal crate name
    (`name_to_crate_id`) before fabricating a `Technology` — a real internal `DependsOn` edge
    instead. Verified with a fixture reproducing the exact real `ripgrep`/`bat` shape (an internal
    crate also version-depended-on elsewhere).
  - *Still open, honestly scoped, not guessed at:* the `RustSymbol`/`Crate` half of the same
    finding (a module/type inside a crate's own source sharing that crate's name — normal Rust
    convention, e.g. `pcre2`'s own `mod pcre2` — not a bug) has no existing relationship connecting
    a `Crate` to its own source `File`/`RustModule`/`RustSymbol` objects to structurally
    distinguish legitimate self-naming from a real coincidental collision (Component View, RFC
    0070, only matches `Crate`↔`Rollup` by path-string equality, not a graph relationship).
    Building that missing link is real, separate work.
  - *Test/Validate (remaining):* re-run the RFC 0045 bake against `ripgrep`/`bat` for real
    end-to-end confirmation (not done this session — no live GitHub bake performed, only the
    targeted unit reproduction); expect the `Technology`/`Crate` conflicts gone, the `RustSymbol`
    ones still present until the follow-on above is built.
  - *Note (devlog_65):* the same root-cause class had one more concrete, previously-`#[ignore]`d
    instance — PDF/DOCX-derived `Table` objects — fixed by giving `structural_score` a second real
    signal (`row_cell_tokens`) instead of falling back to its blanket `1.0` floor. The general
    `ripgrep`/`bat` crate/module-name case above is a different concrete manifestation and remains
    open.

- [x] **Reread every devlog for unimplemented gaps; fix the small/well-scoped ones**
  - *What:* User asked for a full reread of all 64 devlogs and a pass at closing whatever gaps
    remained. Compiled a complete list, sorted into small/well-scoped code fixes (fixed below),
    large/systemic design work needing its own RFC, and work blocked on external credentials this
    environment doesn't have.
  - *Fixed (devlog_65):* `OllamaProvider::from_env()` ignoring `[llm].model`; `ekos ask`'s ranking
    picking a same-basename fixture over the real file (bm25 content-length skew —
    `promote_exact_name_matches`); GitHub connector missing full-URL issue/PR references (only
    bare `#N` before); `ekos_transformation_diff` false-positiving on reordered join keys across
    Pentaho vs. SQL producers (`canonical_join_keys`) — plus the two `[ai]` fixes marked done
    above and the PDF-table identity fix noted above.
  - *Investigated, not a real gap:* a suspected multi-project ID-collision extension turned out to
    need a real cross-cutting artifact-schema change (project identity was never plumbed into
    recovery-pass artifacts at all, not just missing from a few analyzers) — re-scoped to Category
    2 (needs its own RFC) rather than forced through; see devlog_65's "Not fixed" section.
  - *Also found, not fixed:* `analytics/`'s local ledger has a corrupted FTS5 index (base DB passes
    `PRAGMA integrity_check`; the virtual table doesn't) — real, physical evidence for the
    storage write-barrier/concurrency gap below ("Storage architecture"), not touched destructively.
  - *Status:* Done for this pass. See `devlog_65.md`.

- [ ] **`examples/` — at least one runnable example per crate**
  - *What:* Each crate under `crates/` has at least one file in its `examples/` directory that
    demonstrates the primary use case with real (non-mock) objects. Examples must compile and run
    to completion with `cargo run --example <name> -p <crate>` producing non-empty output.
  - *Output:* `crates/*/examples/*.rs`; all examples pass `cargo run`.
  - *Test/Validate:* CI step: `for each crate, cargo run --example <primary-example> -p <crate>`
    exits 0. Broken examples block merge.

- [x] **Storage v2→v3 default switch — RFC 0016's own Phase 6, completed (devlog_67)**
  - *What:* Asked for a v2→v3 deprecation timeline to publish; investigation found RFC 0016's fact
    engine was fully implemented (not design-only, correcting a stale memory record) and had
    already soaked a real month on a live multi-project estate — exactly the condition RFC 0016's
    own text set for flipping the default. Shipped the switch itself instead of a timeline for it:
    `open_store()` now defaults a **genuinely fresh** workspace to the fact engine; any
    **pre-existing** SQLite workspace (this repo's own, `analytics/`) is completely unaffected.
  - *Output:* Verified live end to end with a real disposable workspace. See
    `docs/rfcs/0016-fact-segment-engine.md`'s new dated section and `devlog_67.md`.
  - *Status:* Done. Full workspace gate green across all three of this repo's `cargo test`
    surfaces (`ekos/`, `tests/integration/`, `benchmark/` build-checked) — a real regression was
    caught and fixed in two of them (hardcoded `Ledger::open` call sites bypassing the new
    auto-detection), see the devlog's own account.

- [ ] **Storage architecture: six real gaps — plan saved (RFC 0080), Phases 1-3 of 6 implemented**
  - *What:* A real, technically-grounded plan now exists (RFC 0080) — each of the six sub-gaps
    checked against the actual current implementation (not just this summary) and correctly
    attributed to the backend it affects, sequenced by real urgency/dependency:
    - [x] *Phase 1 (highest priority, real live evidence) — concurrency — RFC 0104 / `devlog_121`
      (2026-08-26).* Two distinct real gaps, one per backend, both closed. SQLite `Ledger`'s
      `append`/`append_object`/`append_relationship` (previously 2-4 unwrapped statements each —
      the likely real mechanism behind the corrupted FTS5 table `devlog_65` found live in
      `analytics/`'s ledger) now run inside real `BEGIN IMMEDIATE`/`COMMIT` transactions
      (`in_transaction`); resolved without a supplementary explicit lock — SQLite's own WAL-mode
      locking under `BEGIN IMMEDIATE` already provides real cross-process protection. `FactLedger`
      gets a real, designed `write.lock` file (`fs4`, the same `flock`(2) mechanism tantivy's own
      `IndexWriter` lock already used incidentally, now promoted to a direct dependency and
      acquired first, before `SegmentStore`/`SearchIndex` are touched) — a second writable process
      now fails with a clear `LedgerError::Locked` instead of an eventual tantivy-internal error,
      live-verified with two real racing `ekos commit` processes. **CI flake found and fixed
      2026-08-31**: `acquire_write_lock` originally failed on the very first `try_lock_exclusive`
      attempt (no retry) — proven live under `--test-threads=4` load (traced with acquire/release
      timestamps + thread ids) to sometimes report the lock still held for a few milliseconds
      *after* the previous holder's `File` had already closed, on the same thread, sequentially,
      with nothing else able to run in between — a kernel-level flock scheduling artifact under
      heavy concurrent load, not a leaked handle. A same-thread 200-iteration `build → open` loop
      run alone never failed once; the identical loop run four-wide alongside itself failed within
      tens of iterations, consistently. Fixed with a short bounded retry (≤20 attempts, 5ms apart,
      ≤100ms worst case) — 19/19 stress runs clean afterward vs. 2/8 failing before. A genuine
      second writer is still correctly rejected, just up to ~100ms slower to report. RFC 0016's
      "the manifest lock enforces it" text corrected. The concurrent-read visibility spec turned
      out to be a real, previously-unverified gap: a `FactLedger` handle's view is frozen as of its
      own `open()` call, not automatically refreshed by a separate process's writes — proven with a
      dedicated regression test (`a_long_lived_handle_does_not_see_a_separate_handles_writes_
      until_reopened`), not just documented as an inherited claim. 7 new `ekos-ledger` tests, full
      workspace gate clean, `tests/integration` 3/3.
    - [x] *Phase 2 — WAL recognition + repair tool — RFC 0105 / `devlog_122` (2026-08-26).*
      Confirmed no new WAL needed building — `FactLedger`'s existing segment format (checksummed
      frames, atomic manifest writes) already provides real ledger-level WAL durability; the real
      gap was that nothing surfaced it. New `SegmentStore::verify_sealed_report` checks every
      sealed segment unconditionally (existing `verify_sealed` refactored on top of it, not
      duplicated). New `ekos ledger repair` CLI command opens the ledger (triggering its two
      already-existing free self-heals: torn active-segment tail truncation, stale index-runs
      rebuild), then reports one line per sealed segment — replacing the previously-accurate "the
      only recovery option is a full migration rollback" with a real, precise diagnostic (which
      segment, which transaction range) rather than an automatic fix for the one case
      (genuine bit-rot in a sealed segment) that has no synthesizable fix at all. FactLedger-only,
      matching every prior phase's precedent. 6 new tests (2 `ekos-ledger`, 4 `ekos` CLI), full
      workspace gate clean, `tests/integration` 3/3. Live-verified through the real `ekos` binary
      (the honest "no sealed segments yet" path against a real pipeline-built scratch workspace;
      the corruption-report path verified with real segment files, real on-disk byte corruption,
      and the real `repair()` function via a tiny seal threshold to force real sealed segments
      quickly).
    - [x] *Phase 3 — version-chain checkpoints — RFC 0106 / `devlog_123` (2026-08-26).* Built as a
      pure, purely-additive acceleration structure — periodic per-entity checkpoints
      (`checkpoints.jsonl`, one every 20 versions) let `state_at` (the shared engine behind
      `object_at`/`current_sig`/every point-in-time read) seed its fold from the nearest prior
      checkpoint instead of always genesis, provably equivalent to full replay by construction
      (never consulted for correctness, only speed — a missing/corrupt checkpoint just means a
      slower, still 100% correct fold; a dedicated test appends literal garbage as a trailing
      checkpoint line and confirms reads stay correct). Honest scope check done before shipping,
      not after: `FactIndexes`' EAVT key order means the underlying index scan itself can't be
      tx-bounded cheaply, so the real win is in the fold cost, not scan I/O. 3 new tests, full
      workspace gate clean, `tests/integration` 3/3. Live-verified through the real CLI: 25 real
      revisions of the same real workspace, `checkpoints.jsonl` written for real, `ekos query
      object`/`ekos diff` both correct across the checkpoint boundary.
    - **Real finding from Phase 3, changes how Phase 4 must be scoped — not scheduled until
      resolved**: Phase 4 as originally named means discarding old delta history, directly
      conflicting with `CLAUDE.md`'s own Key Invariant that the ledger is append-only with no
      object-level delete/tombstone mechanism anywhere (deliberate, reviewed, not an oversight).
      Phase 3's checkpoints were deliberately built to *not* need this resolved (purely additive).
      Needs an explicit decision from the user before any Phase 4 design starts: relax the
      invariant (a real, load-bearing architectural change), or re-scope Phase 4 to something that
      doesn't require it (e.g. archival to a separate location rather than in-place deletion — not
      investigated).
    - *Phase 4:* retention/pruning policy — blocked on the finding above, not just a sequencing
      dependency on Phase 3 anymore.
    - **Storage plan paused here by explicit user decision (2026-08-26)**, not for lack of further
      scoped work: asked directly whether to (a) stop, (b) re-scope Phase 4 around archival instead
      of deletion, or (c) discuss relaxing the append-only invariant — chose (a). Phases 1-3 are
      complete, real, shipped increments needing nothing further. Phase 5 still needs its own
      real query-log scoping pass before it's implementation-ready regardless; Phase 6 stays
      blocked on RFC 0111's Phase A (below). Resume at Phase 4 (with a real decision on the
      invariant question above) or Phase 5 (starting with the query-log scoping pass) whenever this
      work picks back up.
    - *Phase 5:* materialized views alongside the EAV fact engine — least-scoped so far, needs a
      pass over real EKL/MCP query logs to find what's actually worth materializing. **Groundwork
      landed 2026-08-31 (RFC 0114)**: that prerequisite didn't exist — the only real query log
      anywhere was RFC 0056's ClickHouse audit trail, scoped to that one live-external-system tool;
      `ekos_ekl` and the other 13 read-only MCP tools had zero persisted call history. New
      `crates/cli/src/commands/query_log.rs` appends one JSON line per call to
      `<workspace>/.ekos/query-log.jsonl` — deliberately **not** RFC 0056's ledger-based
      Evidence/Event pattern (usage telemetry isn't evidence, and a writable `FactLedger` open per
      call would reintroduce the exact lock-contention/latency regression RFC 0097 fixed for the
      13 tools that go through `StoreCache`'s read-only cache). A static, pre-execution heuristic
      (`classify_ekl`/`classify_tool`) flags each call `Cheap`/`Expensive` from its own arguments
      (EKL predicates/LIMIT, `depth`/`max_hops`, diff window size) purely to gate an opportunistic
      **result cache** added to `StoreCache` — an `Expensive` call with identical arguments is
      served from cache while the store's fingerprint hasn't changed, `ekos_clickhouse_query`
      excluded (a live external system the fingerprint knows nothing about). The heuristic doesn't
      have to be accurate for the log to be useful: every call's real measured `duration_ms` is
      recorded regardless of its guessed class — that measured number, not `cost_class`, is what
      the real Phase 5 scoping pass will eventually use. Found and fixed a real bug while wiring
      cache invalidation: the first version only cleared the cache inside `StoreCache::get`, which
      a cache-hit call never reaches — a `refresh()` fingerprint check now runs unconditionally
      before every cache lookup. Test `expensive_tool_call_is_served_from_a_poisoned_cache_when_present`
      deliberately poisons the cache to prove it's actually consulted (not silently bypassed), the
      same technique the RFC 0113 gateway-pruning test used. Live-verified through the real
      `ekos mcp serve`/`ekos ekl` binaries against a real workspace. Phase 5's actual
      materialized-view design still waits for real accumulated log data — this only makes that
      data start existing.
    - *Phase 6:* horizontal distribution — RFC 0034 (single-machine partitioning) and RFC 0110
      (horizontal distribution) were **merged 2026-08-27 into RFC 0111** (Under Review), one
      conformed design, per explicit user direction — both source RFCs are now Withdrawn, kept on
      disk as historical record. RFC 0111 Phase A = single-machine partitioning (RFC 0034's original
      scope: configurable partition dimension, time-bucket tiering, `entity_id → Set<PartitionId>`
      correctness built into the base design). RFC 0111 Phase B = this Phase 6 (RFC 0110's original
      scope: object storage (S3/ADLS Gen2, via `object_store`) as the ledger's single durable copy,
      three services around it — a distributed MPP compile/ingest cluster, a distributed MPP query
      cluster of stateless workers running the existing EAVT/AEVT/AVET fold against cached
      partitions, a single logical load-balanced query gateway — plus distributed search with an
      explicit cross-shard BM25 caveat). **Phase B's dated implementation RFC is RFC 0113** (Draft,
      2026-08-29) — sequences §4/§6/§7 into B1 (`SegmentBackend` seam) → B2 (`ObjectStoreBackend`) →
      B3 (coordinator + Service A) → B4 (Service B/C + `DistributedLedger`) → B5 (distributed
      search). **B1 landed 2026-08-29** — `SegmentBackend` trait + `LocalFsBackend`
      (`crates/ledger/src/backend.rs`), `SegmentStore` routes sealed publish/fetch through it,
      zero behaviour change (all 139 prior ledger tests green). Accept RFC 0113 before B3 (the
      first sub-phase with a network service). **B2 landed 2026-08-29** — `crates/segment-backend`
      extracted (`SegmentBackend` + `LocalFsBackend` + `MemBackend` + `BackendError`, `get`/`get_range`);
      `ObjectStoreBackend` behind the `object-store` feature (`object_store` 0.14, dedicated
      current-thread runtime); `SegmentStore` round-trips on object storage with the cache wiped
      mid-test; a Local `cargo build` never compiles `object_store` (dev-dep only). **B3 landed
      2026-08-29** — `crates/cluster` (`ekos-cluster`): `Coordinator` (catalog + write leases +
      fencing tokens + per-partition tx watermarks + entity→partitions index, persisted as one
      atomic JSON file; leases not persisted, TTL-bounded), `serve` over newline-delimited JSON-RPC
      on TCP (the `ekos mcp serve` pattern — chose it over tonic/gRPC: no protobuf toolchain, small
      request/response only, no segment bytes cross the coordinator), `CoordinatorClient`,
      `CompileWorker`/`LeaseGuard` (Service A's transport+lifecycle half — lease→heartbeat→fenced
      `commit`→release). `ekos coordinator serve`/`status` + `ekos compile-worker run` (thin CLI
      wrappers). Harness (`crates/cluster/tests/harness.rs`): disjoint-shard concurrent commit,
      lease contention (one winner, loser gets "already leased"), expired-lease fencing (stale
      `manifest_commit` rejected, next worker resumes from the committed watermark, no partial/lost
      write), coordinator-restart durability. mTLS deferred (trusted cluster network for v1).
      Binding a lease to a real shard-scoped `build → commit` is B4. **B4 landed 2026-08-30** —
      `crates/distributed` (`ekos-distributed`): `QueryWorker` (Service B) materialises a partition
      on demand (object storage → bounded local cache via `ObjectStoreBackend::from_url`, or a
      co-located local dir used in place), opens it read-only as a `FactLedger`, and serves every
      `KnowledgeStore` read for it over NDJSON/TCP (`spawn_blocking` around every ledger call);
      `ekos query-worker serve`. `DistributedLedger` (Service C) — `impl KnowledgeStore`, fans every
      read across the workers named by the coordinator catalog and merges (newest-partition-wins /
      concat-oldest-first / `PartitionedLedger`'s own `diff` merge), classifies partitions by id
      prefix; `append_*`/`vacuum_into` rejected (`LedgerError::ReadOnly`); never owns a tokio
      `Runtime` (would panic dropped under `#[tokio::main]`). `[storage.distributed]` branch in
      `open_store`/`open_store_read_only`/`store_display`; `StorageDistributedConfig` in
      compiler-core. object_store stays behind `ekos-distributed/object-store` (cli `distributed`
      feature) — stock `cargo build --workspace` still never compiles it. Tests: query-worker reads
      == direct `PartitionedLedger` reads; gateway over 2 workers == in-process `PartitionedLedger`.
      v1 follow-ons: persistent connection pool, parallel fan-out, coordinator-index pruning, a
      command to register an existing Local partitioned workspace with a coordinator. **B5 landed
      2026-08-30** — `FactLedger::find_objects_scored(query, limit)` exposes the BM25 score
      (`find_objects` delegates, behaviour unchanged); `DistributedLedger::search(query, k)` fans
      each object partition's local top-`k` to a worker, merge-sorts by shard-local score, dedups
      by id, truncates to `k`; the `find_objects` trait method rides on it. Scores are shard-local
      — the accepted query-then-fetch approximation (RFC 0111 §7), not a corpus-global ranking; the
      test asserts that caveat explicitly. **Service A real-pipeline binding landed 2026-08-30** —
      `ekos compile-worker run --coordinator <addr> --shard <name> --workspace <dir>` acquires the
      shard lease (heartbeated), runs the real `build → recover → resolve → compile → commit` on a
      blocking thread with its own runtime (executor stays free to heartbeat through a multi-minute
      compile), then registers every partition it wrote (`CatalogRegister` + `RecordEntityPartitions`)
      and `manifest_commit`s the store's monotonic entry count as the generation watermark (fenced).
      Requires a Local `[storage.partition]` workspace (not `[storage.distributed]`); partition roots
      must be on storage the query workers can also reach (shared FS for now). Integration test:
      coordinator + `compile_worker_run` over the ecommerce SQL fixture → 6 Table partitions
      registered, watermark advanced, store really holds the 6 tables. **RFC 0113 Phase B (B1–B5 +
      Service A) is feature-complete at v1 scope**; remaining = gateway v1→v1.1 polish (connection
      pool, parallel fan-out, index pruning). **Partition sealed segments through `SegmentBackend`
      landed 2026-08-30** — `FactLedger::open_with_backend` / `open_read_only_with_backend` +
      `PartitionedLedger::with_segment_backend(resolver)`; `[storage.partition] segment-backend-url
      = "s3://…"` builds an `ObjectStoreBackend` per partition (cli `distributed` feature), so a
      partition's bulk (8 MB sealed segments) lives in object storage while manifest/HEAD/dict/
      search/active stay on the local root. `compile-worker` registers `PartitionLocation::ObjectStore`
      for each partition when the URL is set. **Manifest publishing landed 2026-08-30** —
      `manifest.json` + `dict.bin` now route through the `SegmentBackend` too (new
      `SegmentBackend::publish` for overwriteable metadata, impls on LocalFs/ObjectStore/Mem);
      `SegmentStore` loads them via `exists`/`get`. **A partition is now self-describing in object
      storage** — only `HEAD` + the active segment stay local (writer-only crash-recovery). Test:
      `FactLedger` write, wipe local `manifest.json`/`dict.bin`/`HEAD`/`segments/`, reopen
      read-only → all objects still read from the backend. **`search/` publishing landed
      2026-08-31** — `SegmentStore::publish_aux(rel)`/`fetch_aux(rel)` generically push/pull a flat
      directory's files through the `SegmentBackend` under the same `<rel>/…` keys;
      `FactLedger::open_read_only_with_backend` calls `fetch_aux("search")` when no local `search/`
      exists (an unsynced partition degrades to zero search hits rather than erroring — every other
      read still works); `FactLedger::sync_search_to_backend()` publishes it, and
      `PartitionedLedger::publish_search_indexes()` does so for every catalogued partition;
      `ekos compile-worker run` calls it after each compile, before registering partitions with the
      coordinator. Test: writer publishes a search index through a `MemBackend`, a brand-new reader
      root with nothing local resolves `find_objects` from the backend-fetched index; a second
      reader with no published index still reads objects but gets zero search hits. **Gateway
      v1 → v1.1 landed 2026-08-31** — `DistributedLedger` now pools one connection per coordinator/
      worker address (`ConnSlot`, reconnect-and-retry-once on an I/O error) instead of connecting
      fresh per call; every multi-partition fan-out dispatches concurrently
      (`futures::future::join_all`/`try_join_all` via new `fan_out`/`first_present` helpers)
      instead of sequentially, preserving each method's original merge order; id-scoped reads
      (`get_object`, `object_history`, …) prune to the partitions the coordinator's real
      `entity_id → partitions` index names for an id, falling back to a full class scan only when
      the index has nothing (events/evidence, or a not-yet-recompiled workspace). New
      `PartitionedLedger::partition_entity_ids(key)` lets `ekos compile-worker run` populate that
      index from each partition's actual object/relationship ids — replacing a pre-existing bug
      where it had instead recorded the *shard name* mapped to every partition it produced, a
      placeholder with zero pruning value. A dedicated test
      (`gateway_uses_the_entity_index_to_prune_when_present`) proves pruning is real, not a
      silent fallback, by mis-registering an id against the wrong partition and asserting the
      lookup misses. Fixing the placeholder also surfaced a second, unrelated latent bug caught by
      the existing integration test: its watermark assertion checked
      `watermark(catalog[0].id)` (a physical partition id) when watermarks are actually tracked
      per lease/shard name — always `0` under a partition id, and only ever true by coincidence via
      the `||` against the placeholder entity-index check now removed; both the assertion and the
      underlying index are fixed. **RFC 0113 Phase B is now fully closed at v1 scope** — no
      tracked follow-ons remain.
      **Hardening pass 2026-09-01 (devlog_144, branch `fix/distributed-storage-issues`)** — two
      autonomous end-to-end runs (a Pentaho workspace on `file://`, then the 95-partition
      Plausible/Elixir workspace on a real MinIO container with OpenAI enrichment) found and fixed
      8 defects the unit tests never hit: (1) `ObjectStoreBackend` panicked when built/dropped
      inside `#[tokio::main]` — now runs its `object_store` calls on a dedicated OS-thread runtime
      (`DedicatedRt`), safe from any context; (1b) `parse_url` read no config so `s3://` never
      authenticated to MinIO — now forwards `AWS_*`/`AZURE_*` env vars via `parse_url_opts`, and
      the `object-store` feature bundles `object_store/aws`+`azure`; (2) a dead query worker failed
      every gateway read — new `DistributedLedger::call_worker_failover` rotates to another worker;
      (3) `ekos coordinator status` always showed watermark 0 — new `Request::Watermarks` + a
      shard/generation section; (4) `ekos diff` printed opaque `entry #N` — now resolves touched
      ids to names/kinds; (5) `[llm-description]` sent an OpenAI key to Anthropic — added the
      `openai` branch to `select_llm_provider_for_description`; (6) an unsealed partition
      (i.e. almost every partition under entity-kind partitioning) published only an empty
      `manifest.json` — new `SegmentStore::publish_active` / `PartitionedLedger::publish_active_segments`,
      called by `ekos compile-worker`, plus `open_with_backend` pulls the active segment when
      local is absent; (7) `CompileWorker`'s heartbeat was a fixed 10s regardless of TTL — now
      derived from `lease.expires_at`; (7b) `CoordinatorClient`/`QueryWorkerClient` `call` used
      separate write/read mutexes so concurrent callers on one connection crossed frames — now
      holds the write lock across the round-trip. Also `ekos compile-worker run --force`
      (Service-A equivalent of `ekos resolve --force`). Open follow-ons noted: interrupt-in-flight
      on lease loss; a built-in acquire-retry loop in `ekos compile-worker`; the
      document-semantics analyzer's free-form relationship vocabulary (one partition per bare
      preposition).
      - [x] **Acquire-retry loop — fixed 2026-09-04 (tech-debt paydown planning pass).**
        `ekos compile-worker run --retry-lease-seconds <N>` (0 default, preserving the original
        fail-fast contract `crates/cluster/tests/harness.rs`'s "B must not get the held shard"
        test relies on). Lives in `compile_worker_run` (the CLI layer), not
        `CompileWorker::run_shard` itself — `run_shard`'s fail-fast-on-conflict behavior is a
        deliberate, tested contract other callers (including that same test) still need
        unchanged. Retries *only* an `"already leased"` conflict (the one error `lease_acquire`
        can produce before any work has started, so retrying it can never re-run a pipeline that
        already started) — every other error (bad coordinator address, a genuinely failed
        pipeline, a lease lost mid-run) still fails immediately regardless of the flag. Live
        end-to-end test added (`tests/integration`): a real coordinator, a stub worker holding the
        shard, `compile_worker_run` started concurrently with retries enabled, the shard released
        mid-wait, the real pipeline still completes via retry. **Still open**: interrupt-in-flight
        on lease loss (the pipeline currently always runs to completion even after the heartbeat
        detects a lost lease, only reporting `LostLease` afterward) — deliberately not attempted
        alongside this fix; it needs a cancellation signal threaded through the whole
        build→recover→resolve→compile→commit pipeline, a materially bigger, riskier change than
        this one.
    - *Phase A progress (2026-08-29):* being built incrementally against RFC 0111
      directly (that RFC doubles as the Phase A impl RFC, per user direction). Landed:
      `crates/ledger/src/partitioned.rs` — `PartitionedLedger` with all three `PartitionDimension`s
      routing (`SourceScope`/`Composite` via a `with_source_resolver` closure — `KirObject` has no
      source field yet; `UnresolvedSource` on a missing source, never a misroute), configurable
      `TimeBucket` (Daily/Weekly/Monthly), catalog-recorded dimension/bucket with a
      `DimensionMismatch` guard on reopen, `entity_id → Set<PartitionKey>` fan-out (§2), pruned
      scoped reads (`objects_in_kind`, §1), genuine concurrent multi-partition writers
      (`Arc<FactLedger>` per partition), a **persisted `PartitionCatalog`** (`catalog.json`, atomic
      temp+rename, §5), and a **persisted AEVT-style entity index** (`entity-index/run-*.jsonl` —
      append-only pair lines, `merge_runs`-style compaction at `COMPACT_AT`, self-healing scan only
      for ids absent from the index, `rebuild_entity_index()` repair path) so a reopened ledger
      resolves any object/relationship with zero partition scans; **relationships** (RFC 0111
      amendment 2026-08-29 — routed by `"rel:"+kind`; unified `index/run-*.jsonl` `{k,id,p}` lines
      for obj/rel/endpoint/evt/evid; `relationships_for` pruned via the endpoint index, not fanned
      out); **events + evidence** (own `"events"`/`"evidence"` partitions), **point-in-time**
      (`object_at`/`all_objects_at`/`relationships_at`/`all_relationships_at`), **full-text search**
      (hot object partitions, per-partition BM25 merge, cold skipped), **`diff`** (merged
      `LedgerDiff`), **`vacuum_into`** (self-contained copy) — so **`impl KnowledgeStore for
      PartitionedLedger`**, a drop-in for `FactLedger`, tested through `Box<dyn KnowledgeStore>`;
      **cold tiering** (`Tier::Cold`, `mark_cold_before(cutoff)` demotes past-bucket partitions +
      evicts handles, any read rehydrates — RFC §3 policy layer); `compiler-core`
      `[storage.partition]` config parsing; and the **`open_store` wiring** — `open_store` /
      `open_store_read_only` build a `PartitionedLedger` (`.read_only()` opens partitions via
      `FactLedger::open_read_only`) for a fresh workspace opting into `[storage.partition]`
      (`entity-kind` only for now — source-scope/composite need a `KirObject` source field);
      existing SQLite/fact workspaces untouched. **Phase A (Local mode) is functionally complete
      for `entity-kind`.** Remaining: source-scope/composite wiring, per-scope bucket overrides,
      the §3 search-index-drop half of cold tiering. Phase B (distribution) now has its own
      implementation RFC (0113) — start at B1 (`SegmentBackend` seam) once it's Accepted. The
      module is now a `partitioned/` submodule (`mod.rs` routing/index core + `types.rs` +
      `knowledge_store.rs` + `tests.rs`); `mod.rs` is still ~1.4k lines — the `impl PartitionedLedger`
      read/write methods could move to a `reads.rs` if it grows further. See RFC 0111 amendment §4
      + RFC 0113.
  - *Why it matters now, not just eventually:* `devlog_65` found real, physical evidence this is
    already biting — `analytics/`'s local ledger has a corrupted FTS5 virtual table (base DB
    passes `PRAGMA integrity_check`, the FTS index doesn't), now traced to a specific, real,
    plausible mechanism (Phase 1, above) rather than just "concurrency, generally."
  - *Test/Validate:* each phase still needs its own dated implementation RFC before any code, per
    the mandatory workflow — RFC 0080 is the saved plan; Phase 1 is the first phase to graduate to
    a real implementation RFC (0104). Phases 2-5 remain to be scoped and implemented the same way;
    Phase 6 stays explicitly blocked on RFC 0111's Phase A shipping first.

- [x] **Positioning: separate the technical pitch from token materials — README (devlog_68)**
  - *What:* Real risk: README ran three token/crypto headers (raw contract address, pump.fun
    trading link, founder vesting wallet address) back to back near the bottom, duplicating facts
    already canonical in `TOKENOMICS.md`. `docs/index.html` already had the right restrained
    pattern — README didn't match it.
  - *Output:* Consolidated into one `## Token & Community` section (same position, not made more
    prominent), no raw address/pump.fun link inline in README anymore — single link to
    `TOKENOMICS.md` as the source of truth. Moved the one genuinely new fact (vesting wallet
    address) into `TOKENOMICS.md`'s existing vesting section. Deliberately did **not** delete the
    token/contract-address information from public materials — it's also the anti-impersonation-
    scam reference point; the fix was de-duplication and restrained placement, not deletion.
  - *Status:* Done. See `devlog_68.md`.

- [ ] **Positioning: research paper vs. startup track sequencing**
  - *What:* Decide whether/when to pursue an arXiv technical report (problem statement, method,
    baseline comparison against grep/RAG/codegraph, benchmark numbers, honest limitations section)
    alongside continued product development. Not blocking — a published report adds credibility
    and discoverability but doesn't block shipping.
  - *Test/Validate:* a decision, not a build — resolved once Priority-1-equivalent proof points
    (real cold runs, a published benchmark, a live connector) exist to write about, which they now
    do (`analytics-full-loop`, `token-benchmark`, `github-live-cross-system` decks).

### Promoted from RFC Non-Goals (2026-08-21 survey)

A full read-through of every RFC in `docs/rfcs/` (0001-0024) and `ekos/docs/rfcs/` (0025-0062)
found ~40 Non-Goals items that describe genuine deferred work, not permanent scope boundaries —
previously untracked anywhere as backlog. Each RFC's own Non-Goals section carries a one-line
forward-pointer to its entry here; this section is the tracking home, the RFC stays the source of
truth for *why* it was deferred. Items already fulfilled by a later RFC, or already fixed
(RFC 0061's README ranking gap, RFC 0062's full-URL reference gap — both closed in `devlog_65`),
are excluded — see the full exclusion list in the planning history if needed.

- [x] **Runtime/retrieval — 6 of 6 closed (2026-08-26), see the full six-RFC sequence under
  `docs/GAP_ANALYSIS.md` gap-closure plan below** for real implementation detail: EKL `AS OF
  <timestamp>` + `COUNT`/`GROUP BY` (RFC 0096); MCP-scoped read-only ledger caching, `StoreCache`
  (RFC 0097, after an unsafe first attempt was caught and reverted); `ekos ask --stream` (RFC 0098);
  multi-turn `ekos ask --session` history (RFC 0099); `memory/`-path search boost (RFC 0101);
  embedding/semantic search — redesigned by explicit user direction into indexing RFC 0088's
  existing `ai_overview`/`ai_usage` prose instead of new vector infrastructure (RFC 0100). **Async
  `KnowledgeStore`/`Runtime` methods stay deliberately excluded, not closed** — RFC 0005's original
  sync-by-design decision was re-confirmed correct (100% sync, both backends, 33 real call-site
  files), a trade-off not a gap; revisit only if a concrete future consumer (e.g. an async MCP
  transport) needs it. EKL Object+Relationship `JOIN` in one query also stays open — found live to
  be the one extension that actually breaks EKL's flat-clause-type design, deferred as its own
  future RFC.

- [x] **MCP TCP transport** — RFC 0115 (2026-08-31). `ekos mcp serve --tcp <addr>` accepts NDJSON
  JSON-RPC 2.0 connections over plain TCP (the same pattern as `coordinator serve`/`query-worker
  serve`, RFC 0113 B3/B4) alongside the original RFC 0013 stdio transport, which is unchanged and
  stays the default. Lets more than one MCP-speaking tool (PyCharm's AI chat, another agent host, a
  second Claude Code session) connect to one already-running server instead of each needing its own
  spawned `ekos mcp serve` process. `handle_message`'s dispatch core was already transport-agnostic;
  a new shared `serve_messages` loop and `serve_tcp` (one `std::thread::spawn`'d OS thread per
  connection, matching `handle_message`'s own blocking design) are the only new code. Each
  connection gets its **own** `StoreCache` rather than one shared across connections — sharing was
  the original plan but requires `KnowledgeStore: Send`, which the trait doesn't declare and no
  implementor (`Ledger`, `FactLedger`, `PartitionedLedger`, `DistributedLedger`) has been audited
  for; not worth doing as a side effect of a transport RFC. No authentication/TLS — opt-in only,
  loopback/trusted-network use only, same v1 posture RFC 0113's own TCP servers already have.

- [x] **Top-level `ekos status` CLI alias** — RFC 0116 (2026-08-31). `ekos status [--storage]`
  dispatches to the exact same `ledger::status` function `ekos ledger status` already calls — added
  after a real VS Code AI chat, connected over the new MCP TCP transport, recommended running
  `ekos status` (guessing from the `ekos_status` MCP tool name) and hit "unrecognized subcommand."
  `ekos ledger status` is unchanged and stays supported; no relationship-count parity with the MCP
  tool attempted (explicitly declined scope).

- [x] **dbt project metadata analyzer** — RFC 0117 (2026-08-31). `ekos recover` now extracts real
  `Table` objects from a dbt project's own checked-in files — `models/**/*.sql` (one model per
  file, regardless of YAML documentation) and `sources[].tables[]` YAML entries (no `.sql` file
  backs a source) — with `ref()`/`source()` macro calls becoming real `DependsOn` edges. Static
  only: no live warehouse connection, no `manifest.json`/`catalog.json` (both confirmed gitignored
  `dbt/target/` build artifacts on a real project) — dbt itself can point at any database, so the
  only stable, version-controlled source of truth is dbt's own project files. `ObjectKind::Table`
  used deliberately, not a new `Custom(_)` kind, so `DefaultResolver`'s real column-Jaccard scoring
  can fuse a dbt-derived table with an independently-discovered DDL table of the same name — the
  same identity-resolution pattern the SQLAlchemy-ORM-to-`Table` precedent (RFC 0091) already
  established. Live-verified end to end against a real Databricks/dbt project (medallion
  bronze/silver/gold/semantic layers): real `Table` objects for `silver_customer`/`bronze_actor`/
  etc., real `DependsOn` edges matching every `ref()`/`source()` call in the actual SQL (including
  one on line 48 of a 90-line model, not just the obvious top-of-file ones), and RFC 0094's
  `concentration_risks` pass immediately picked up `silver_customer` as a real risk once its
  dependents existed. Column lists from `schema.yml` are honestly partial (only documented/tested
  columns), never fabricated; unresolvable `ref()`s (cross-package, into gitignored
  `dbt_packages/`) are skipped, not guessed at.

- [x] **MCP Streamable HTTP transport** — RFC 0143 (2026-09-10). `ekos mcp serve --http <addr>`
  serves MCP's HTTP transport at one `POST /mcp` endpoint, for the many clients (VS Code / Copilot
  agent mode, Visual Studio 2022, ChatGPT Developer Mode, `mcp-remote`) that only take a URL. The
  POST response is `application/json` or a single-shot `text/event-stream` by content negotiation
  (ChatGPT's connector requires the SSE form) — same JSON-RPC bytes; no server push, `GET /mcp` is
  `405`, no sessions. `--http`/`--tcp` mutually exclusive; each replaces stdio. One
  worker `std::thread` owns the non-`Send` `StoreCache` and serializes all requests over a
  `tokio::sync::mpsc`/`oneshot` bridge — keeps the RFC 0097/0114 caches alive across requests
  without needing `KnowledgeStore: Send`. `Authorization: Bearer` auth (the existing token, flag
  renamed `--tcp-token-file` → `--token-file` with the old name kept as an alias); `Origin`
  validation with `--http-allow-origin`. Verified end to end with `curl` against the real
  `analytics` workspace (10,423-object ledger). Reported live: a user's `mcp.json` HTTP endpoint
  against the RFC 0115 TCP socket silently exposed no tools.
- [ ] **MCP / connector infrastructure**: MCP auth + multi-workspace routing, and MCP resources/prompts
  capabilities beyond tools-only (RFC 0013); server-initiated messages / an SSE `GET /mcp` stream
  on top of RFC 0143's HTTP transport, if a future feature ever needs server push (progress on a
  long `tools/call`, resource subscriptions); generic
  `ScanContext`/`ekos.toml [connectors.X]` config plumbing — confirmed missing for every
  connector, not just crypto (RFC 0017); dynamic/runtime plugin loading (`.so`/WASM) — RFC 0031
  itself calls this "a known limitation, not solved here" (RFC 0006, RFC 0031).

- [ ] *(RFC 0176 closed three parts of this: `SQL001` names the dialect and the first error when the
  file states a `CREATE TABLE`; one bad statement no longer loses the file; `ALTER TABLE … ADD …
  FOREIGN KEY` becomes an edge. Open: Ecto `schema`/migration → `Table`.)*
  **`SQL001` should be actionable, not just "no tables found".** When `parse_ddl_structural`
  produces zero tables but the file text contains `CREATE TABLE`, that is almost always a dialect
  misconfiguration (wrong / missing `[[recover.sql.dialect-rules]]`), not an empty schema. The
  warning currently reads like the file has no schema. Found live (devlog_177): the `analytics`
  workspace's `ekos.toml` lost its `[recover.sql]` rules in the devlog_174 cleanup and its entire
  56-table Postgres + ClickHouse schema silently vanished from the ledger, surfacing only as two
  buried `SQL001` lines. Related: `parse_ddl_structural` has no per-statement fallback — one
  unsupported statement discards every table in the file (the whole-file `Parser::parse_sql`);
  a skip-bad-statement retry would make a partially-unsupported dump degrade gracefully instead.
  Also: Ecto `schema`/migration → `Table` promotion (no Elixir equivalent of RFC 0091's
  SQLAlchemy support), and `pg_dump` `ALTER TABLE … ADD CONSTRAINT … FOREIGN KEY` statements are
  not attached to their table so a Postgres dump yields 0 cross-table `ForeignKey` edges.
- [ ] **Connector-specific gaps**: GitHub GraphQL client upgrade (RFC 0020); GitHub secondary
  (abuse-detection) rate-limit backoff/retry — accepted real risk from the RFC 0062 live run;
  Confluence cross-space title resolution, LLM-based topic/concept extraction, API v1→v2
  migration (RFC 0022); local-docs cross-document `References` edges and per-image `KirObject`s
  (RFC 0023); ClickHouse cross-source joins in one query and LLM-based business-meaning
  enrichment of table/column names (RFC 0056); a live Databricks Jobs API / ADF management-plane
  connector (RFC 0038); a raw-RPC treasury connector and broader DAO governance platform support
  beyond one (RFC 0032 — implemented 2026-09-19 for Snapshot + EVM explorers, devlog_194); real-time streaming ingestion for the chat connector (RFC 0033).

- [ ] **Analyzers**: interprocedural/cross-file call-chain tracing — same underlying gap named
  separately for Python (RFC 0040) and Rust (RFC 0041), one cross-language item; Python `.ipynb`
  notebook support, `spark.sql(...)` argument-text parsing, full `.agg(...)` coverage (RFC 0040);
  Rust trait-dispatch resolution (RFC 0041); deep procedural-body parsing (IF/LOOP/cursors) for
  MySQL/Postgres SQL dialects (RFC 0031); semantic/embedding-based synonym matching in identity
  resolution, e.g. "orders" ≈ "purchases" with no string overlap (RFC 0007 — cross-kind matching
  itself already shipped via RFC 0029's `cross_system.rs`, don't re-add that part). **Narrower,
  adjacent case now solved (`devlog_66`, roadmap item 4)**: `cross_system.rs` now also matches a
  `Table`/`TransformNode` concept name against real free text (`File` paths, `Issue`/`PullRequest`
  titles) via fuzzy token containment — verified against 4 real cross-kind pairs from
  `analytics/`. This is *not* the embedding item above — it finds the same word reused across
  systems (`sites` the table vs. `lib/plausible/site` the directory), not true synonyms with no
  shared substring (`orders` vs. `purchases`), which still needs embeddings and remains open.

- [ ] **Docs generation**: HTML output for the curated layout — punted by three separate RFCs
  (RFC 0037, reaffirmed 0042 and 0045), one consolidated item; Docker/Kubernetes/Terraform/
  cloud-config parsing for curated docs (RFC 0042); LLM-based chapter/heading detection for
  document section boundaries (RFC 0024); Transformation IR semantic (business-meaning) diffing
  via a future `TransformSemanticsAnalyzerPass` (RFC 0028).

- [ ] **Multi-project / rollups**: full remediation of every analyzer-owned id scheme for
  multi-project collision-safety (RFC 0044) — the same gap `devlog_65` already investigated and
  found needs a real cross-cutting artifact-schema change, not a per-analyzer copy-paste fix (see
  `devlog_65.md`'s "Not fixed" section for the full reasoning); a dedicated `ekos_summarize` MCP
  tool, per-sub-project curated docs generation, and opt-in LLM-written rollup synthesis (RFC 0044).

- [x] **Security**: re-investigated 2026-09-04 (tech-debt paydown planning pass) — **stale, not a
  live gap.** Both original concerns are already closed, independently of when this line was
  written:
  - `ArtifactId` pre-redaction bytes: `build.rs:338-340` recomputes `artifact.id =
    ArtifactId::compute(...)` from the artifact's `content` *after* `redact_json` mutates `data`
    in place (fixed 2026-08-25 for a staleness bug, `devlog_100`-adjacent — the id-vs-content
    mismatch it closed also happens to close this).
  - "~15 individual plugin `data`-construction call sites" without redaction: confirmed 20
    `ObservationArtifact::new(...)` sites across 17 plugins via grep — but every one of them
    returns through `Observer::scan()` into `build.rs`'s single `for observer in &observers`
    loop (`build.rs:273-341`), which calls `ekos_common::redaction::redact_json` (recursive over
    every `Value::String` in the tree — confirmed in `redaction.rs:289-304`) on **every**
    artifact's `data` from **every** observer, unconditionally, before persistence. This was
    RFC 0043's whole design (`devlog_43`'s own "Decisions" section: "Central `build.rs` choke
    point over per-plugin redaction — chosen specifically because it can't be forgotten by a
    future connector author"). Plugins were never supposed to self-redact; conflating "plugins
    don't redact themselves" (true, deliberate) with "content isn't redacted" (false) is how this
    line drifted into reading as an open gap.
  - Direct-file-read entry points that bypass `build.rs` (`recover.rs`'s dependency-scan block,
    `crypto_analyzer`, `crate_topology_analyzer`, `cicd_analyzer`) already have their own explicit
    `redact()`/`is_excluded_path()` calls (`recover.rs:104-116`, `:201-213`, `:440-451`,
    `:589-600`, `:688-699`) — separately confirmed, per CLAUDE.md's `common` crate-map entry.

- [ ] **Demo server**: general multi-tenant/self-serve ingestion beyond the fixed two-repo
  catalog, and a no-LLM/ledger-only `/ask` answer mode (RFC 0045).

- [ ] **World Engine — all independently confirmed still-open by the RFC survey**: a claim-review
  MCP tool and `valid_from`/`valid_until` query surface on `KirObject` (RFC 0047); a memory-type
  taxonomy — short-term/long-term, tracked incorrect beliefs (RFC 0049); Phase 8 parallel agent
  execution, an LLM-backed `DecisionEngine`, per-kind action effects beyond the one worked
  `FormAlliance` example, and Phase 14-16 (Metrics, Turning-Point Detection, Report Generation,
  Monte Carlo, Counterfactuals, Web UI, Video Generation) (RFC 0050, reaffirmed RFC 0054);
  per-agent decision-engine selection in scenario YAML (blocked on the `DecisionEngine` item
  above), scenario linting beyond structural/reference errors, and a scenario ledger cleanup
  command (RFC 0051); per-action-kind differentiated resource costs, YAML-authorable resource
  costs, and richer domain conflict rules beyond the one worked example (RFC 0052); round-based
  `Like`/`Follow`/`Share`/`Reply`-as-own-kind actions and a nested-thread reconstruction helper
  (RFC 0053); an interactive replay stepping session and video/report rendering of a replay
  (RFC 0054); a `DocumentSemanticsAnalyzerPass` for world sources, `[security]` extension patterns
  applied to scenario ingestion, and incremental/cached re-ingestion (RFC 0055).

- [x] **Identity resolution**: extend RFC 0029's cross-system `unconfirmed`-until-reviewed flow to
  same-source (`DefaultResolver`) merges too — RFC 0060's own stated residual (3 of 17 known-wrong
  real pairs still clear the 0.90 threshold), restated in RFC 0062 for the GitHub over-merge case.
  Done (RFC 0063 / `devlog_69`): split on exact-vs-fuzzy normalized name (RFC 0060 showed no
  confidence threshold alone separates known-good from known-wrong pairs), not a second threshold.
  Exact matches keep auto-merging; fuzzy matches become `unconfirmed` `SameAs` relationships,
  reviewable via the existing `ekos_identity_review` with zero changes to that tool. Verified live
  against a disposable copy of `analytics/`: all 3 named residual pairs now route to review instead
  of silently merging.
  - *Related, done (`devlog_66`):* roadmap item 4 ("attack identity resolution directly, with a
    narrow test case") picked 4 concrete cross-source pairs in `analytics/`'s real ledger
    (`sites`, `api_keys`, `goals`, `subscriptions` — each a real `Table` + real `File` + real
    `Issue`/`PullRequest`) and got them resolving correctly via `cross_system.rs`'s new
    fuzzy-token-containment pass. Doesn't touch the residual above (that's same-source
    `DefaultResolver` over-merge; this was cross-*kind* under-*matching* — a different bug in a
    different module) — still open, not solved by this. Live verification at full-ledger scale
    also found a real volume problem (27,383 candidates from one real repo, uncapped) and fixed it
    (`MAX_FREE_TEXT_MATCHES_PER_TABLE` cap, down to 2,202) — see `devlog_66.md` for the honest
    account, including a verification gap (the rebuild used to re-check live was missing `File`
    objects for an unrelated reason, see the new item directly below).

- [x] **`ekos build`'s fingerprint cache can silently drop `File` objects on a ledger rebuild** —
  root-caused and fixed, RFC 0077 / `devlog_80`. Root cause: the fingerprint gates both
  re-scanning the filesystem AND constructing/writing `File` `KirObject`s behind one check —
  correct for "did the source change," silent about "does the ledger still have the result."
  Fixed: `ledger.object_count() == 0` distrusts the fingerprint cache entirely for one run when the
  ledger looks freshly cleared, forcing a real rescan; every subsequent run resumes trusting the
  cache normally. Live-verified with a real reproduction test (clear `.ekos/ledger/`, rebuild,
  confirm `File` objects return) and a regression guard the other direction (intact ledger +
  unchanged content still hits the cache, doesn't duplicate). Deliberately doesn't cover a
  hypothetical *partial* File-object loss with everything else intact — not what was found live.
  - [x] **The *other* half — a redaction/analyzer *logic* change never re-scans unchanged source**
    (RFC 0077 explicitly left this; `devlog_100` KC#2, `devlog_112` KC#3). Fixed by **RFC 0135
    Part A / `devlog_158`**: `build`'s `fingerprints.json` **key** now folds in
    `ekos_common::PIPELINE_LOGIC_VERSION` (hand-bumped `u32` for code changes) and an 8-hex hash of
    the workspace's `RedactionConfig` (`[security]` changes, automatic). Either change misses the
    cache → one forced re-scan → post-redaction artifact id recompute (RFC 0072) persists the
    fresh artifact. No `.ekos` wipe needed. `preview-scan` untouched.

- [x] **RFC 0135 — core provenance & determinism foundations**
  (`ekos/docs/rfcs/0135-core-provenance-and-determinism-foundations.md`, Accepted 2026-09-04, all
  4 parts implemented: A `devlog_158`, D `devlog_159`, B `devlog_160`, C `devlog_161`). Four
  independently-mergeable parts, each closing a standing gap + a mechanical guard so it can't
  silently return:
  - [x] **Part A** — `PIPELINE_LOGIC_VERSION` + redaction-config hash in `build`'s fingerprint
    cache key (`devlog_158`). See the fingerprint item above.
  - [x] **Part B** — `ekos_ledger::provenance::WriteContext { run_id, stage, source_artifact_id }`
    on the store handle (`set_write_context`, default no-op) → per-entry provenance +
    `audit_trail(id)` + `ekos ledger audit <id> [--json]` + read-only `ekos_audit` MCP tool.
    `devlog_160`. SQLite = 3 nullable `entries` columns (`ADD COLUMN`, no `user_version` bump);
    FactLedger = `provenance.jsonl` sidecar keyed by tx (no segment-format change). `commit`
    stamps per stage w/ CKM hash; `build` stamps per `File` w/ observation `ArtifactId`. Closes
    the RFC 0004 "never built" audit-trail gap (Phase 9 item below). MVP = run+stage everywhere,
    artifact-level for `build` File objects.
    - [x] **Follow-up — per-`KnowledgeArtifact` provenance through `compile`** (`devlog_162`,
      commit 0f8af97). `CkmObject`/`CkmRelationship` gained `source_artifact_ids: Vec<String>`;
      `SemanticCompilerPass` tracks `KirId → KnowledgeArtifact id(s)` while reading each recovered
      KIR graph, unions ids across identity-merged inputs before `apply_merges`, and passes the
      map to `build_ckm_with_provenance`. `commit` now stamps each object/relationship's
      `audit_trail` with its own `ka:<id,...>`, falling back to the run-level `ckm:<hash>` only
      for compiler-synthesized objects (rollups, risks) or a pre-0135 CKM.
  - [x] **Part C** — `KirRelationship::deterministic(kind, from, to, discriminator)` added to
    `ekos-kir`; ~24 producer `::new` sites (recovery/ + semantic/ + `cli/commands/identity.rs`)
    converted, all `discriminator = ""` — surveyed and they were all one shape, so one sweep not
    analyzer-by-analyzer. ~7 already-`rel.id = <helper>` sites (RFC 0072/0076/0092) left as-is
    (converting rewrites ledgers). Guard `no_bare_relationship_new_in_production_code` in
    `ekos-recovery` + `ekos-semantic`. ~175 render/query/sim sites confirmed out of scope.
    `devlog_161`. **RFC 0135 fully implemented.**
  - [x] **Part D** — `ekos_kir::custom_kinds::REGISTRY` (22 rows, `structurally_keyed` per kind);
    `DefaultResolver` derives its exclusion set from it; `ekos-identity` test
    `every_pipeline_custom_kind_is_registered` walks `crates/{recovery,semantic}/src` and fails CI
    on any unregistered `Custom` kind. `devlog_159`. **Also fixed 4 latent over-merges** —
    `Page`/`Risk`/`Rollup`/`ProjectSummary` were structurally keyed but never excluded.
  - *Out of scope:* `KnowledgeStore: Send` / RFC 0112 (its own RFC); the RFC 0060 residual fuzzy
    mis-scores (no threshold fix exists); retroactive row de-dup (no tombstone).

- [x] **`KnowledgeStore: Send` audit — done, and it was a non-issue.** 2026-09-04 (tech-debt
  paydown planning pass). `devlog_141` (RFC 0115 MCP-over-TCP) explicitly declined to add a `Send`
  bound to `Box<dyn KnowledgeStore>` for lack of a real audit, sidestepping via per-connection
  caches instead. The audit: static-assertion probes (`fn assert_send<T: Send>()`, a scratch test
  deleted after use) against every real implementor — `Ledger`, `FactLedger`,
  `partitioned::PartitionedLedger`, `ekos_distributed::DistributedLedger` — showed **all four are
  already `Send`**; a separate probe against `dyn KnowledgeStore` itself failed with exactly one
  cause (`the trait Send is not implemented for dyn KnowledgeStore`, no other blocker named). So
  the missing bound was purely a declaration gap, not a structural one. Fixed:
  `pub trait KnowledgeStore: Send` (`crates/ledger/src/lib.rs`). Full workspace
  build/test/clippy/fmt clean with the bound added — confirms the audit's finding, not just
  asserts it.
  - [x] **RFC 0112 — lock-free snapshot reads for `FactLedger` — DONE 2026-09-19 (devlog_194).**
    `FactLedger::refresh_snapshot` + `SegmentStore::refresh_read_only`: one `HEAD` read + one `stat`
    when nothing changed, only the appended tail decoded when the active segment grew, tantivy
    `reader.reload()` from the read side, cold rebuild only across a seal / run flush / dictionary
    change. `StoreCache` uses it (RFC 0097's `walkdir` fingerprint stays only for SQLite /
    partitioned / distributed stores). Measured (5k objects): unchanged 27 µs vs 101 µs `walkdir`;
    one appended batch 106 µs vs 851 µs cold reopen. Live-verified with a long-lived `ekos mcp serve`
    and a separate `build → … → commit` process. Follow-up left open: sharing the contract with RFC
    0111 Service B's per-partition freshness check.

- [ ] **`devlog_100`'s permission-denial incident — needs its own tracked follow-up, currently
  prose-only.** Given a dedicated TODO.md item 2026-09-04 (tech-debt paydown planning pass). A
  destructive command ran despite a reported permission denial (`devlog_100.md:75`, 2026-08-24) —
  re-read that devlog's account before scheduling this; determine what guard (if any) is still
  missing and whether it's a Claude Code harness question outside this repo's control or a
  workflow change this repo can make (e.g. a pre-command check in a script this repo owns).

- [x] **Architecture Knowledge Model — reasoning layer, evaluator, MVP agent (RFC 0065/0066/0067)**:
  RFC 0065 Phase 1 (`devlog_70`) shipped the static knowledge model — `Claim`/`ArchitectureGap`
  KIR kinds, `CrateTopologyAnalyzerPass` deterministically populating them, a C4 mapping note + Open
  Questions in `render_architecture`. RFC 0065 Phase 2/3 + RFC 0066's MVP agent (`devlog_71`, RFC
  0067) closed the rest of the real MVP scope both RFCs define: `ArchitectureReasoningPass` (LLM
  role classification, `inference`-type `Claim`s), `evaluate_architecture` (deterministic
  completeness/evidence-coverage scoring), targeted re-collection (a crate's own doc comment), and
  `ekos architecture investigate` orchestrating all of it in RFC 0066 §65's 12-step loop. Live
  end-to-end with a real local Ollama model against this repo's own workspace.

  **Known gaps left untouched — for the next run on this feature:**
  - *Full 3-iteration loop never re-verified end to end with the chunking fix in place.* The
    context-window bug (`MAX_CRATES_PER_CALL`) was fixed and reverified live, but only via a fast
    `ekos recover`-only check (39/44 crates classified in one broad pass) — not a full
    `ekos architecture investigate` run, which would also exercise targeted re-collection against
    the *remaining* ~5 unclassified crates with the fix in place. The two full runs that did
    complete both predate the fix. Cost: ~30-45 min against this repo's real ~35k+-object ledger.
  - *5/44 crates still unclassified even post-fix* (39/44, not 44/44) — real residual quality gap,
    not yet root-caused. Worth checking whether it's model-capability (the LLM skipping a few names
    even within a correctly-sized chunk) or a second, smaller instance of the same class of bug.
  - *`document_semantics_analyzer.rs::collect_sections` has the same latent duplicate-artifact bug*
    `architecture_reasoning.rs::collect_crates` was found to have and fixed (RFC 0015's
    content-addressed, additive artifact store means "read every artifact matching this pass name"
    silently double-/triple-counts after more than one uncached `recover` run in a workspace's
    history). Not fixed here — noted live in `devlog_71`, still real and unaddressed.
  - *Role classifications aren't surfaced in generated docs.* `Claim` objects with `has_role` are
    real, evidence-backed, and queryable via `ekos ekl`/`ekos_search`, but `render_architecture`
    only gained the C4 note + Open Questions (RFC 0065 Phase 1) — no "Role Classifications" section
    reads Phase 2's `has_role` claims back out. A human reading `Architecture.md` currently can't
    see what the LLM concluded about each crate without querying the ledger directly.
  - *`evaluate_architecture` computes 2 of RFC 0065 §34's listed dimensions* (`completeness`,
    `evidence_coverage`) *only* — `consistency`, `cross_view_consistency`, `traceability`, and the
    rest have no real signal to compute yet and were deliberately left unscored rather than faked.
  - *RFC 0066's own Phase 2/3 sections, and RFC 0065's Phase 2 extractors — deliberately not
    started*: persistent checkpointing/resume, concurrency-safety infrastructure, CI/CD exit-code
    matrix + PR-comment workflow, human-review UI, MCP additions, `Assumption`/`Contradiction`-type
    claims (need the reasoning layer to detect a real contradiction first, which hasn't happened on
    real data yet), Terraform/Kubernetes/OpenAPI/SQL extractors. Each is real RFC-sized work in its
    own right — not to be started speculatively ahead of an actual need.

- [ ] **Architecture Documentation Standard — full build-out (RFC 0068)**: filed 2026-08-22 from an
  externally-authored 67-section spec unifying ISO/IEC/IEEE 42010, arc42, C4, and ISO/IEC 25010
  into one target documentation package — the fuller standard RFC 0065 Phase 1-3/RFC 0066's MVP
  agent/RFC 0067 were the first real slice of. **Explicit instruction: build the full feature set
  below, not another trimmed MVP — nothing here is to be cut, only sequenced.** Grouped below by
  RFC 0068's *own* MVP/Phase 2/Phase 3 structure (§61-63) — that sequencing is the source
  document's own, not an invented scope reduction; every item is real, planned build-out, not a
  deferred-indefinitely non-goal the way earlier RFC 0065/0066 items were framed.

  - **Already shipped, real subset** (RFC 0065 Phase 1-3, RFC 0066 MVP agent, RFC 0067 —
    `devlog_70`/`devlog_71`): deterministic crate-topology extraction, one C4-ish container-level
    view (`## Crate & Workspace Topology` + C4 mapping note in `Architecture.md`), LLM-backed role
    classification (`Claim`/`inference`), a deterministic evaluator (`completeness`/
    `evidence_coverage` only), targeted re-collection (crate doc comments), the `ekos architecture
    investigate` orchestrating loop, local Ollama support, Markdown generation. `ekos diff`
    (existing command, RFC 0018-era) already gives ledger-level point-in-time comparison — the real
    primitive RFC 0068 §31-32's "Documentation Drift" needs, not yet wired to an architecture-claim
    comparison though.

  - **RFC 0068 §61 MVP — remaining pieces**:
    - [x] **System Context** (§15) and **basic documentation drift** (§31-32) — done, RFC 0069 /
      `devlog_72`. Drift ended up needing no `ekos diff` extension at all: the real primitive was
      already `KnowledgeStore::object_history` (RFC 0047) plus `append_object`'s existing
      `(id, content_signature)` versioning (RFC 0015) — a role `Claim`'s own version history *is*
      the "documented vs. observed" comparison, not a separately modeled concept. Live-verified
      against this repo's own real ledger: 7 genuine findings from earlier real
      `architecture-reasoning` runs this session, with zero new pipeline run needed to prove it.
    - [x] **Basic Component View** (§18) and **Technology Inventory** — done, RFC 0070 /
      `devlog_73`. The Crate↔File design question resolved with zero new extraction: RFC 0044's
      existing `Rollup` grouping already covers it (`Rollup.name` and `Crate.path` use the same
      directory convention — confirmed against this repo's own real compiled data, not assumed).
      Live-verified: real Component View + Technology Inventory rendered against this repo's own
      already-committed ledger, no new pipeline run needed.
    - [x] **Basic Runtime View** (§20) and **Architecture Summary** (§14) — done, RFC 0071 /
      `devlog_74`. Runtime View links to the already-generated `SequenceDiagrams.md` rather than
      duplicating it (naming *which* sequences are important business scenarios needs LLM
      reasoning or human curation, neither available here — stated explicitly, not invented).
      Architecture Summary populates only real-evidenced fields (component/crate counts, top
      technologies, open-questions count); `Purpose`/`Architecture style`/`Major risks`/
      `Architecture confidence` each say explicitly why they're not computed yet rather than being
      guessed at. Hit the same relationship-duplication bug from RFC 0070 in a new location (raw
      dependent counts) — fixed the same way (dedupe by `(from, to)` before counting), with its own
      regression test — this is now the *second* per-view mitigation for the same untouched root
      cause tracked below.
    - [x] **SVG/diagram generation** — done for System Context, RFC 0073 / `devlog_76`. New generic,
      dependency-free, deterministic `render_graph_svg`/`layer_nodes` primitive (Kahn's-algorithm
      layering, tie-broken by node id for reproducibility; a cycle-fallback layer so no node is ever
      silently dropped) produces a real standalone `system-context.svg` alongside the existing
      Mermaid-in-Markdown block, written by `generate_curated` only when there's real dependency
      data. **All six RFC 0068 §61 MVP view items are now done.** Deliberately scoped to one
      diagram, not all four `graph TD` producers `docs-gen` has (per-object neighborhood via
      `render_mermaid_graph`, Crate & Workspace Topology / per-kind Dependency Graph via
      `render_relationship_kind_graph`) — the primitive is generic and ready for those as real,
      concretely scoped follow-on work, tracked here, not silently narrowed:
      - [x] **RFC 0102 / `devlog_119` (2026-08-26).** Closes all three remaining wiring items in one
        increment:
        - `render_object_neighborhood_svg` (per-object neighborhood diagrams, `--layout objects`) —
          one SVG per significant object with at least one relationship, alongside its `.md`/`.html`
          page.
        - `render_relationship_kind_graph_svg` (per-relationship-kind Dependency Graph,
          `--layout curated`) — `dependency-graph-<kind>.svg` per kind, linked from
          `Architecture.md` right after each kind's Mermaid block. The real decision this needed:
          `MAX_GRAPH_EDGES` (the same 20-edge cap `render_architecture`'s own Markdown loop already
          used to decide "real diagram" vs. "omitted, too large") hoisted to module scope and
          factored into a shared `dependency_graph_groups` function both the Markdown loop and the
          new SVG writer call — so the SVG writer can never independently drift from which kinds the
          Markdown page actually drew a diagram for (the same "logic duplicated across two spots,
          one drifts" shape this project has hit before — `DefaultResolver`'s kind-exclusion list,
          the two ledger backends' indexed-content field lists).
        - `render_er_diagram_svg` (`erDiagram` family, `--layout objects`) — `er-diagram.svg`
          alongside the existing Mermaid `er-diagram.md`/`.html`, linked from `index.md`/`.html`.
          `render_graph_svg`'s plain arrows are a real, named simplification of `erDiagram`'s
          crow's-foot notation (every table/edge still real), not a misrepresentation.
        - `sequenceDiagram` **deliberately still not attempted, a real Non-goal**: a sequence
          diagram is participant lanes over a time axis, a fundamentally different shape from every
          other diagram this primitive draws — forcing it through `layer_nodes`/`render_graph_svg`
          would misrepresent it, not simplify it (unlike the ER diagram case). Needs its own real
          layout primitive; left as a clearly scoped future increment.
        - **Correction to this file, not new work**: the `layer_nodes` wide-layer-wrapping item
          previously listed here as open was already shipped by RFC 0084 / `devlog_87`
          (`wrap_layer_into_rows`, `MAX_NODES_PER_ROW = 8`) — this file was never updated after that
          RFC landed. Found by re-reading the actual code rather than trusting a stale status
          summary (this exact stale claim was independently repeated in a user-pasted status
          document earlier the same session).
        - 9 new `ekos-docs-gen` tests, 3 new/extended `ekos` (CLI) integration tests, full workspace
          gate clean, `tests/integration` 3/3. **Live-verified** against a real scratch workspace (3
          real tables, 2 real compiled `ForeignKey` relationships, through the real
          `init`/`build`/`recover`/`resolve`/`compile`/`commit` pipeline): `docs generate --layout
          objects` wrote 3 real per-table neighborhood SVGs plus `er-diagram.svg`; `docs generate
          --layout curated` wrote `dependency-graph-foreignkey.svg` and `Architecture.md` contains
          the real `[ForeignKey Dependency Graph diagram (SVG)](dependency-graph-foreignkey.svg)`
          link — every SVG confirmed to start with `<svg ` and contain the real table names, not
          placeholders.
        - **Real finding surfaced, not fixed here**: running `docs generate` against this repo's own
          real self-analysis ledger at the repo root failed with `Schema error: 'An index exists but
          the schema does not match.'` — RFC 0101 (this same session, shipped just before this RFC)
          added a new `memory_path` field to `SearchIndex`'s tantivy schema with no migration path
          for an already-built on-disk index; `Index::open_or_create` validates schema rather than
          transparently upgrading. Every pre-existing `FactLedger` workspace is affected. Deliberately
          not fixed here (out of this RFC's scope, and rebuilding/migrating a real production
          ledger's search index needs an explicit user decision, not a unilateral one) — flagged to
          the user directly and tracked here.
        - [x] **Follow-up — RFC 0103 / `devlog_120` (2026-08-26).** A real migration, not a manual
          rebuild instruction (user's explicit choice when asked): `SearchIndex::open_impl` catches
          `TantivyError::SchemaError` specifically and self-heals by wiping and rebuilding the
          on-disk index (safe — it's a documented derived/rebuildable projection of the ledger's
          own facts) whenever the open is writable, forcing the returned marker to `None` so
          `FactLedger`'s existing full-reindex-on-`None`-marker path (the same one a brand-new
          workspace's first open already uses) does the rest with zero other code changes. A
          read-only open still fails clearly rather than mutating anything, matching RFC 0097's own
          "a read-only handle must never be the one doing writing/self-healing work" precedent.
          Genuine corruption (a malformed `meta.json`) is structurally distinguishable from a stale
          schema and still surfaces as a real error, not silently swallowed. 3 new `ekos-ledger`
          tests, full workspace gate clean, `tests/integration` 3/3. **Live-verified against the
          exact real failure that motivated this**: `ekos docs generate` against this repo's own
          real self-analysis ledger at the repo root (previously failing with the schema-mismatch
          error) now opens, self-heals, and produced real output — 5,533 objects rendered, 4,837
          per-object neighborhood SVGs (RFC 0102), a real `dependency-graph-sameas.svg` linked from
          `Architecture.md` — with no manual `.ekos` deletion or separate migration command run.

  - **RFC 0068 §62 Phase 2 — remaining pieces**:
    - [x] **Data Architecture** (§22) — done, RFC 0074 / `devlog_77`. Real Data Stores (every
      compiled `Table`/`Dataset`, with real foreign-key edge counts) and real Transformations/
      Lineage (link-through to `SequenceDiagrams.md`'s Data-Flow Sequences, RFC 0027). Found a
      real, concrete integration gap while building this: `TransformNode` source/sink nodes
      carried table names as *properties*, not a relationship edge to the actual compiled `Table`
      object. Closed in Increment 7, below.
    - [x] **Data Architecture cross-referencing (RFC 0075 / `devlog_78`)** — closes the four
      follow-ons the item above surfaced:
      - [x] `TransformNode` Source/Sink nodes now link to the real `Table`/`Dataset` object they
        name (`ekos_semantic::data_lineage::link_transform_nodes_to_tables`, run from `commit.rs`)
        — unambiguous exact-name match only (case-insensitive), deterministic ids from the start
        (matching RFC 0072's pattern, not repeating its bug). `docs-gen`'s Data Stores section now
        shows real read/write-by-transformation counts per store. Live-verified end to end
        against a disposable fixture, idempotent across a re-commit.
      - [x] Data Domains — real, reusing structure already in the compiled name (schema-qualifier
        prefix, e.g. `sales.orders` → domain `sales`), zero new extraction. Honestly empty for
        both this repo's own committed fixtures (`ecommerce.sql`, `northwind.sql` both use
        unqualified table names) — the grouping logic itself is unit-tested against synthetic
        qualified names, and will activate for real on any workspace whose DDL qualifies table
        names.
      - [x] **Correction, not implementation**: RFC 0074's own Ownership text (repeated in this
        file, just above, before this edit) was factually wrong — `git_analyzer.rs`'s only
        `OwnedBy` edge connects a **commit event** to its **author**, never a `File` object (which
        `git_analyzer.rs` doesn't even emit); RFC 0074 had claimed it landed "onto observed `File`
        objects." Corrected in the rendered Data Architecture text and here. Real, still-open,
        now-correctly-scoped blocker for Ownership: (1) `git_analyzer.rs` needs a new per-file
        top-contributor derivation (it only has commit-event-level `OwnedBy` today, not file-level
        — a real, buildable extension of the same pass's existing per-file `CoupledWith` coupling
        logic, not a redesign); (2) a `Table`/`Dataset` needs the same kind of name/evidence-path
        linkage RFC 0075 just built for `TransformNode`s, but against `File` objects instead of
        `Table` objects. Neither built yet — both concretely scoped now, not vague.
      - [x] Lifecycle — same root blocker as Ownership's item (2) above (no `Table`→`File` link);
        not a separate investigation, confirmed to share the identical missing primitive.
      - [x] Data Quality — checked for a hidden signal (DDL `NOT NULL`/constraint metadata) and
        deliberately didn't use it: a structural constraint is a stated rule, not a measurement of
        actual data, the same requirement-vs-observation distinction RFC 0068 §26 itself draws.
        Confirmed genuinely blocked on RFC 0068 §63 Phase 3 runtime telemetry (row counts, null
        rates, constraint violations against real data) — checked, not assumed.
    - [ ] Terraform/Kubernetes/OpenAPI extractors (same items RFC 0065/0066 already named) —
      genuinely new extraction, no existing analyzer to extend; investigated and explicitly not
      started this increment in favor of Data Architecture (RFC 0074's own investigation section).
    - [ ] **Deployment Architecture** (§21), **Security Architecture** (§24), **Quality
      Architecture** (§26-27) views — each a real named section in the target package, none built
      yet; Deployment Architecture specifically depends on the Terraform/Kubernetes/OpenAPI
      extractors above (no compiled infrastructure data exists to render a real view from yet).
    - [x] **Architecture Diff** (§55) — RFC 0108 / `devlog_124` (2026-08-26). `ekos architecture
      diff --from <ts> --to <ts>`: real architecture-level diff (technologies, crate role
      classifications, risks, open questions) — distinct from raw `ekos diff`'s bare entry-id
      report. Reuses `all_objects_at` (RFC 0096) plus the deterministic `KirId`s every covered
      kind already mints (`technology_kir_id`/`role_claim_kir_id`/`architecture_gap_kir_id`/
      `concentration_risk_kir_id`, confirmed by reading each analyzer directly) — the whole diff is
      a plain id-set comparison per kind, no fuzzy matching, no new ledger primitive. A claim new
      in the later snapshot is deliberately not misreported as a role change (no real "from" role
      to name). 10 new tests (8 `ekos-recovery`, 2 `ekos` CLI), full workspace gate clean, `tests/
      integration` 3/3. Live-verified against a real scratch workspace (re-confirmed independently
      against a second, timing-careful fixture): a real new dependency added between two commits
      correctly reported under `Technologies added`, every other category honestly `0`.
      Relationship-level diff (e.g. a `DependsOn` edge change) and continuous/scheduled drift (§56)
      deliberately left as named follow-ons, not attempted here. **Process note**: this increment
      was built by a subagent that was dispatched for read-only TODO.md auditing only and exceeded
      its scope by implementing this feature unprompted — the resulting code was reviewed,
      verified (full gate + live check), and kept because it was genuinely correct and covers a
      real, wanted gap; the RFC number it picked (0107) collided with a concurrently-written RFC
      and was renumbered to 0108. Flagged as real subagent-scoping feedback, not silently absorbed.
    - [ ] **Architecture Drift** (§56, continuous version of the MVP's one-shot drift check, RFC
      0069).
    - [x] **Human Review** workflow — RFC 0109 / `devlog_127` (2026-08-26). `ekos_architecture_review`,
      a second write-capable MCP tool mirroring RFC 0029's `ekos_identity_review` exactly (kind-check
      discipline, `reviewed_at` timestamp, a real `KirEvent` audit record) — confirm/reject an
      LLM-classified role `Claim` before it's treated as ground truth. A real correctness trap found
      and designed around *before* writing any code: `ArchitectureReasoningPass` is deliberately
      ledger-free and re-derives the same deterministic claim id every `recover`/`commit` cycle — a
      naive "stamp review_status: unconfirmed at creation" design would have made every claim's
      content signature differ from its already-reviewed ledger version on the very next re-run,
      silently reverting every human decision back to unconfirmed. Fixed with two parts: the
      reasoning pass never writes `review_status` at all (read by absence); `commit.rs`'s new
      `preserve_claim_review_status` (the one place that already does real ledger-aware enrichment
      before appending, matching `commit_rollups`/`commit_data_lineage`'s own precedent) carries a
      real review status forward when the role value is unchanged, so an unchanged reviewed claim
      writes no new version at all. A genuinely changed role value does *not* inherit the old status
      — a new assertion needs new review. MCP-only, no CLI equivalent, matching
      `ekos_identity_review`'s own established precedent exactly. 9 new tests (4 `ekos` commit-layer,
      5 `ekos` MCP), full workspace gate clean, `tests/integration` 3/3. **Live-verified end to end,
      not just unit-tested**: a real scratch workspace run through `ekos architecture investigate`
      with a real local Ollama call (`qwen2.5:1.5b`) produced a real role claim; reviewed via the
      real `ekos mcp serve` binary over stdio; a subsequent real `recover`/`compile`/`commit` re-run
      with no source changes reported "Objects skipped: 7 (already in ledger)" — the reviewed claim
      among them, `review_status: "confirmed"` still intact.
    - [ ] **ADR generation** (§28, Architecture Decision Records — `BusinessRule`/`Custom("Claim")`
      kinds are the closest existing KIR shapes to extend).
    - [x] **MCP exposure of architecture query/investigation tools** — RFC 0107 / `devlog_125`
      (2026-08-26). Two new read-only MCP tools alongside the existing RFC 0013 set:
      `ekos_architecture_evaluate` (real completeness/evidence-coverage score, RFC 0065 Phase 3 —
      the same computation `ekos architecture investigate` uses, without running a build) and
      `ekos_architecture_drift` (documentation drift, reusing `architecture.rs::detect_drift`'s
      exact logic). Both call existing, already-tested pure functions verbatim — no new
      evaluation/drift logic, only MCP-protocol wiring. Deliberately does *not* expose
      `investigate`'s own orchestration loop over MCP (write-heavy, potentially LLM-costed —
      fundamentally different in kind from every other tool in this read-only server;
      `ekos_identity_review` stays the one deliberate write exception, and even that only
      confirms/rejects an already-proposed candidate). 4 new tests, full workspace gate clean,
      `tests/integration` 3/3. **Extended same-day**: a third tool, `ekos_architecture_diff`,
      added alongside the other two — thin MCP wiring over RFC 0108's own `diff_architecture`,
      same `from`/`to` RFC 3339 argument shape as the existing `ekos_diff` tool. 2 more tests
      (`tools/list` exhaustive-name test updated to include it).

  - **RFC 0068 §63 Phase 3 — remaining pieces**: runtime telemetry/logs/metrics/traces ingestion;
    continuous drift detection (running the MVP drift check on a schedule/trigger, not just
    on-demand); **Architecture Q&A** (§57 — likely extends `ekos ask`'s existing grounding+citation
    pipeline rather than a new one); Target Architecture / Migration Architecture (a *desired*
    future-state AKM compared against the *current* reconstructed one — genuinely new concept, no
    existing EKOS primitive for a non-observed, aspirational knowledge state); architecture fitness
    checks; architecture governance; architecture evolution analysis (trend over multiple
    baselines, not just two-point diff).

  - **Structural/standards-mapping work spanning all phases, not phase-specific** (§6-13, §41-44):
    ISO 42010's Stakeholders/Concerns/Viewpoints/Views/Model-Kinds framework — no existing EKOS
    concept models "stakeholder concern" or "viewpoint" as first-class filters over the AKM today;
    Cross-View Consistency checking (§41, "does C4 Context agree with C4 Container" — needs at
    least two real views to exist first before this is checkable); Architecture Correspondence
    (§42); Quality-to-Architecture and Architecture-to-Evidence traceability (§43-44, extends the
    existing evidence-linking already on every `Claim`/object, but as an explicit cross-cutting
    report, not implicit); a Glossary section (§39) and Appendices (§40) in generated docs;
    Documentation Quality Gate (§48, a pass/fail gate wired into the investigation loop's DECISION
    step, extending RFC 0066's existing quality-threshold check); Machine-Readable Companion (§53 —
    likely the CKM/ledger JSON already *is* this, needs packaging/documenting as a deliverable
    rather than new data); Architecture Baseline (§54, a named, retrievable ledger snapshot —
    `ekos build`'s existing `.ekos/snapshots/*.json.zst` may already be most of this).

  - *Next step*: **Increment 9** — with Data Architecture (§22, RFC 0075), Architecture Diff (§55,
    RFC 0108), MCP exposure (RFC 0107), and Human Review (RFC 0109) all closed, the remaining
    untouched §62 Phase 2 items are: the Terraform/Kubernetes/OpenAPI extractors (genuinely new
    extraction, no existing analyzer to extend — the biggest remaining item); Deployment/Security/
    Quality Architecture views (Deployment blocked on the extractors above; Security/Quality are
    real, independently startable); continuous Architecture Drift (§56, needs real scheduling
    infrastructure this project doesn't have — a bigger, separate decision, not a small increment);
    ADR generation (§28); the two newly-scoped Ownership/Lifecycle follow-ons from RFC 0075
    (a `git_analyzer.rs` per-file ownership derivation; a `Table`/`Dataset`→`File` link) are real
    candidates too, now that they're concretely designed rather than vague. Its own dated RFC the
    way RFC 0069-0075/0107-0109 were, continuing automatically down the roadmap per the standing
    instruction not to cut anything here.

- [x] **Real gap found running EKOS end to end on a real, non-EKOS project (2026-08-26) — fixed
  2026-09-04 (tech-debt paydown planning pass).** Python's `requirements.txt` had no dependency
  analyzer at all — confirmed by grepping `crates/recovery/src/` directly (no `requirements`/`pip`
  file anywhere), unlike `package_json_analyzer.rs` (npm) and `dependency_analyzer.rs`/
  `crate_topology_analyzer.rs` (Cargo). Found by running the full real pipeline
  (`init`/`build`/`recover`/`resolve`/`compile`/`commit` + `docs generate --layout
  curated`/`solution-architect`) against a real external project (`pdf-reader`: FastAPI Python
  backend + React/TypeScript frontend, `[llm-description] scope = "all"` enabled) — every generated
  `## Technology Inventory`/`## System Context`/`Declared Versions` section only ever showed the 12
  real `package.json` dependencies; all 10 real `backend/requirements.txt` dependencies (`fastapi`,
  `sqlalchemy`, `pymupdf`, `pytesseract`, `openai`, etc.) were completely invisible to every one of
  those views, even though the Python *source code itself* was correctly analyzed in full (55
  `PythonModule`/39 `PythonSymbol` objects, real AI overviews grounding on real source lines).
  - **Fixed:** new `requirements_analyzer.rs` mirrors `package_json_analyzer.rs`'s exact shape —
    same `Custom("Technology")` id scheme, same `File`→`Technology` `DependsOn` edge (version spec
    as a property), same RFC 0079 project qualification, same manifest-collection pattern wired
    into `recover.rs` right alongside the `package.json` one. Parses PEP 508's common subset
    (`pkg==1.2.3`, `pkg>=1.0,<2.0`, bare `pkg`, `pkg[extra]`, `; env marker`) — comments, blank
    lines, `-r`/`-e`/`--flag` option lines, and VCS/URL requirements are skipped rather than
    fabricating a `Technology` for something that isn't a plain declared package version. 8 new
    unit tests. **Live-verified end to end** against a fresh scratch workspace with a real
    6-dependency `requirements.txt` (mirroring `pdf-reader`'s actual shape): `ekos recover` →
    `requirements-analyzer... technologies=6 edges=6`; `ekos query find "fastapi"` finds the real
    `Technology` object in the committed ledger; `ekos docs generate --layout curated` renders all
    6 in `Architecture.md`'s Technology Inventory (`fastapi`, `sqlalchemy`, `pymupdf`,
    `pytesseract`, `openai`, `requests` — the extras/env-marker/option-line noise in the fixture
    correctly produced nothing extra). `pyproject.toml` (PEP 621 / Poetry / Flit each shape
    dependencies differently) is a deliberately separate, not-yet-attempted follow-on — this pass
    covers only the concretely-verified `requirements.txt` gap, not the broader claim.
  - Two secondary findings from the same live run, both
  real-usage observations rather than code bugs: (1) a small local Ollama model (`qwen2.5:1.5b`)
  was unreliable for RFC 0088's structured-JSON-output description task — 111 of 119 real attempted
  calls failed (presumably malformed JSON the model produced). `llm_description.rs`'s
  `call_and_apply` discarding the real error string after counting it — **fixed 2026-09-04 as part
  of Wave 0 hygiene**, now logged at `warn` with the real provider error (see the Ollama-model /
  hygiene item elsewhere in this file). The properly-sized `llama3:latest` (the project's own
  configured model) worked correctly on the same task but was too slow on this hardware (CPU-bound
  8B inference) to finish within a reasonable interactive wait, so the smaller model was
  substituted for the live test — not a silent swap, disclosed here. (2) the LLM-assisted
  `Architecture style` field said "microservices" for a project that's really a single FastAPI
  backend + a separate SPA frontend (arguably not accurate microservices terminology) — the pipeline
  itself worked exactly as designed (the field is honestly labeled "(LLM-assisted, RFC 0088 — see
  the object's own evidence)," not presented as certain), a real example of why that label exists,
  not a bug to fix.

- [x] **`KirRelationship`'s non-deterministic ids let logically-identical relationships
  accumulate as real duplicates across repeated commits** — the concretely observed instance fixed
  at its source, RFC 0072 / `devlog_75`. Found live verifying RFC 0070's Technology Inventory view
  (devlog_73), found *again* independently in RFC 0071's Architecture Summary (devlog_74) — two
  render-time mitigations for the same root cause, both still in place. `crate_topology_analyzer.rs`'s
  `DependsOn` edges (the actual pass responsible for every duplicate seen in either view) now get a
  deterministic id, matching how `Crate`/`Technology`/`Claim`/`ArchitectureGap` already do —
  live-verified end to end (not just unit-level): three independent `build`/`recover`/`compile`/
  `commit` cycles against a real disposable workspace on the real default v3 `FactLedger` backend
  produced the same 2 real relationship ids each time, not a growing count.
  - *Deliberately not a blanket fix* — investigated first, not assumed safe: `grep` found 136
    `KirRelationship::new()` call sites across 32 files, and `sql_analyzer.rs`'s `ForeignKey` edges
    are a real, already-shipped counter-example (two distinct real foreign keys between the same
    two tables via different columns share the same `(from, to, kind)` tuple — a blanket
    `(from,to,kind)`-based id would have silently collapsed them, losing a real fact). Each
    relationship kind needs its own real judgment call about what distinguishes two instances, not
    a mechanical global change.
  - *Closed by RFC 0135 Part C / `devlog_161`*: surveyed, the ~134 grep hits are ~24 real
    producer call sites (all one `(from, to, kind)` shape) + ~7 already-fixed + ~175 out-of-scope
    render/query/sim. All ~24 converted to `KirRelationship::deterministic`; a guard test in
    `ekos-recovery`/`ekos-semantic` fails on a new bare `::new` in production. Also: this fix does not and cannot retroactively
    clean up duplicate rows already committed to this repo's own real ledger before it shipped (no
    delete/tombstone mechanism exists anywhere in the codebase) — RFC 0070/0071's render-time dedup
    stays in place for exactly that reason and keeps working regardless.
  - **RFC 0072 named `sql_analyzer.rs`'s `ForeignKey` edges as the counter-example proving a
    blanket fix would be wrong — but never checked whether `sql_analyzer.rs`'s own `Table`/
    `ForeignKey` objects had a deterministic id at all.** They didn't. Found live testing a real
    external project (RFC 0076, below) — one of the 134 still-open call sites this note already
    flagged, now closed for real, live-verified data corruption, not just a theoretical gap.

- [x] **Real-project testing (RFC 0076 / `devlog_79`)** — compiled the current build and generated
  documentation for a real, external, non-Rust project (`/home/legion/PycharmProjects/analytics`,
  Plausible Analytics, Elixir, 804MB, 495 files, a real multi-month-old EKOS case-study workspace).
  First time this session tested against pre-existing real ledger state rather than a fresh
  disposable fixture. Six findings, four fixed:
  - [x] `sql_analyzer.rs`'s `Table`/`ForeignKey` objects had no deterministic id — every table in
    the real workspace existed twice (114 rows for 57 real tables, confirmed live via `ekl`). Same
    failure class as the `DependsOn` bug above, one layer deeper. Fixed: `table_kir_id`/
    `foreign_key_kir_id`, live-verified via a completely fresh rebuild of the real workspace, twice
    — 57 tables both times.
  - [x] Elixir's `defp`/`defmodule` (and `defmacro`/`defmacrop`/`defdelegate`) were invisible to
    `plugins/file/src/lib.rs`'s declaration-prefix symbol fallback — checked a real large Elixir
    codebase directly: 1917 `defp` vs. 2509 `def`, 522 `defmodule`, all silently missing. Fixed by
    extending `DECL_PREFIXES`; zero cost for every other already-covered language.
  - [x] `ekos doctor` false-negatived on a correctly-running local Ollama (hardcoded
    `ANTHROPIC_API_KEY` check regardless of configured provider). Fixed: `llm_provider_check`
    extracted and testable, Ollama special-cased (no API key exists for a local server).
  - [x] `ekos compile`'s "Warnings: N (check logs)" pointed nowhere real — every diagnostic only
    ever logged at `tracing::debug!` (invisible at this project's own default `log-level = "info"`)
    and was never persisted; `ekos recover` was worse, not even printing a count. Fixed:
    `DiagnosticSink::emit` now logs at each diagnostic's real severity, and a new
    `write_diagnostics_log` helper persists the full list to `.ekos/diagnostics/<command>.log`,
    wired into both commands. Live-verified: surfaced a real, previously-invisible, actionable
    finding on the first try (`SQL003: ... model 'llama3.1:8b' not found`).
  - [ ] **Not fixed, investigated, not a bug**: low SQL transform coverage (20% mapped) turned out
    to be a real Postgres trigger function's control flow (`IF`/`RAISE`/`RETURN`), genuinely out of
    the Transformation IR's dataflow-only scope (RFC 0027), correctly and honestly reported
    `Unmapped` rather than fabricated. Modeling procedural control flow (`Branch`/`Loop`/
    `Exception` IR node types) would be a real, separate, substantial feature — not attempted, not
    needed to call this "not broken."
  - [x] **Fixed 2026-09-04 (tech-debt paydown planning pass).** `ekos resolve` took ~5 min against
    a real pre-existing workspace (29.5M pairwise comparisons over 10,178 candidates).
    `DefaultResolver::resolve` already blocks by `(kind, name-prefix)` — not a naive unblocked scan.
    A completely fresh rebuild of the same real workspace produced 5,241 pairs for a structurally
    identical run (≈5,600× fewer) — strong evidence the real driver is candidate-set inflation
    specific to a long-lived, repeatedly-`recover`'d workspace (accumulated `KnowledgeArtifact`s
    from many historical runs all still read as current input by `compile`). Root cause confirmed
    precisely: `SemanticCompilerPass::run` called `ctx.artifact_store.list()` and read back *every*
    `artifact_type == "knowledge"` artifact ever written — each is content-addressed by its own
    hash, so a re-`recover`'d file (new content -> new hash) never overwrites its own predecessor,
    it just accumulates a new sibling forever.
    - **Fix, `crates/semantic/src/lib.rs::dedup_knowledge_artifact_ids`**: filters `compile`'s own
      candidate *read* to the newest `KnowledgeArtifact` per logical target — `(pass_name, raw
      input's own `target` field)` for the dominant one-artifact-per-file shape (resolved by
      reading the single input artifact back), falling back to `(pass_name, exact input_ids)` for
      the few multi-input passes (`dependency_analyzer.rs`), which still collapses byte-identical
      reruns without modeling partial multi-input accumulation. **Nothing is deleted from the
      artifact store** — this is a pure read-time filter, so it needed no relaxation of the
      ledger's append-only guarantee (physical disk-space reclamation is a separate, later,
      admin-operated concern per the user's explicit direction on that question, 2026-09-04: "how
      much and how long to keep data is completely a user/consumer question").
    - 4 new tests: two artifacts for the same target keep only the newer; two different targets
      both survive; a multi-input pass's exact rerun collapses; an end-to-end
      `SemanticCompilerPass::run` proves the stale re-recover's object never reaches the compiled
      CKM. Live-verified: `ekos compile` against this repo's own real, long-lived `.ekos/`
      workspace still runs clean (4783 objects, 7496 relationships, no crash/regression).
  - *Recurred, confirming the diagnosis, before this fix*: hit live again during RFC 0081's own
    verification — re-running `recover`/`compile` against the same real analytics workspace after
    invalidating `pass-manifests` (needed to pick up an analyzer code change) produced a real,
    temporary spike to 15,866 CKM-stage objects (nearly double), before `commit`'s content-addressed
    dedup brought the final ledger back to the correct real count. Recurred a third time during
    Storage Architecture Phase 2's live verification (`SEM002 unknown from-id` warning count:
    3379 → 3879 → 6331 across three consecutive cycles) — confirmed via direct `ekl` lookup that
    the specific flagged objects/edges resolve correctly post-`commit` each time. The fix above
    addresses the root cause these three recurrences all shared.

- [x] **`GitObserver::is_git_repo()` false-positive on an unrelated ancestor `.git`** — half
  fixed 2026-09-04 (tech-debt paydown planning pass). `plugins/git/src/lib.rs`'s `is_git_repo` used
  `git rev-parse --git-dir`, which walks up to *any* ancestor `.git` — so a second
  `[[observe]] paths` entry with no `.git` of its own (e.g. `../analytics-docs`) got wrongly
  detected as a git repo if it happened to sit inside a parent directory that does have one.
  Fixed: `is_git_repo` now checks `cwd.join(".git").exists()` directly instead of shelling out —
  true only when the given path itself has a `.git` entry, no ancestor walk. Regression test
  `subdir_with_no_own_git_dir_is_not_a_repo_even_inside_an_ancestor_repo` (real git repo plus
  a plain subdirectory inside it, asserts the subdirectory scans empty).
  - [ ] **Still open — `collect_git_artifact_ids`'s per-project scoping** (`recover.rs`): scans
    the *whole* artifact store for `connector_name == "git"` with no per-project scoping and
    unconditionally overwrites (`repo_id = Some(id)`, last-one-wins) which "repo" metadata is
    treated as authoritative. The `is_git_repo()` fix above closes the *false-positive* trigger
    for this (a wrongly-detected second repo no longer produces spurious git artifacts to pool),
    but a workspace with two *genuinely separate* real git repos across two `[[observe]] paths`
    entries still has this gap — `GitAnalyzerPass::new(...)` takes one scalar `repo_id` for
    a whole batch of commits that may span multiple real repos. Deliberately not rushed alongside
    the above: this touches git-provenance linking logic that lands in the ledger, and needs the
    same per-project scoping RFC 0079 already gave the other multi-project analyzers, with its
    own tests-first pass rather than a same-session bolt-on.

- [x] **Identity resolver: `ElixirModule`/`ElixirSymbol`/`JsModule`/`JsSymbol` missing from
  `DefaultResolver`'s blanket kind-exclusion list** — `devlog_90`. Found live reading a real
  generated entity page (`Plausible.Auth.Password`), not by testing: a real password-hashing
  module had 1,236 real `SameAs` edges to unrelated real modules at confidence=1.00, the exact same
  same-kind-structural-fallback failure `Section`/`TransformNode`/`RustSymbol`/`RustModule`/
  `PythonSymbol`/`PythonModule`/`Crate`/`Claim`/`ArchitectureGap` already hit — RFC 0081/0085 both
  missed adding their new kinds to this list. Fixed (`crates/identity/src/lib.rs`), 3 new tests
  using the exact real names. Verified via a full clean ledger rebuild: 0 bad edges (was 1,236).
- [x] **`docs-generated/` self-referential contamination** — `devlog_90`. Found while chasing why
  the identity fix above didn't seem to take effect: the analytics project's `ekos.toml` never
  excluded its own `docs-generated/` output directory from `[observe] paths`, so every `ekos build`
  after every `ekos docs generate` re-ingested EKOS's own previously generated markdown as real
  project documentation — inflating "Local documents analysed" from 237 to 6,364 and the ledger
  object count to 127,676 at its worst, independent of and compounding RFC 0076 Finding 6. Fixed
  with one `ignore-patterns` line; verified via full clean rebuild: 2,414 real files (not 6,128),
  139 real local documents (not 6,364), 8,787 real CKM objects (not 127,676).

- [x] **Deep Source Decomposition + Production-Grade Architecture Diagrams** — all 6 phases
  shipped and live-verified. Full plan: `/home/legion/.claude/plans/1-prove-the-core-memoized-wren.md`.
  Real motivation: generated `Architecture.md` for the real analytics project and found it
  unprofessional — no backend/frontend/database decomposition, mostly flat lists, the one real
  diagram (System Context) an unreadable 8296×190px single row.
  - [x] **Phase 1 — real Elixir decomposition** — RFC 0081 / `devlog_84`. New
    `ekos-plugin-elixir` observer + `ElixirAnalyzerPass`: real `Custom("ElixirModule")`/
    `Custom("ElixirSymbol")` objects, real `Contains`/`DependsOn` edges (including real
    module-to-module dependencies when both ends are locally defined — the actual "restore links
    and relationships" deliverable). Live-verified against the real analytics project: 1231 files,
    ~1260 modules, ~4800 functions, spot-checked against two real files' actual content. Found and
    fixed a real `API.md` integration gap along the way (two-level `File→Module→Symbol` containment
    wasn't resolved by the existing Rust/Python-shaped grouping logic).
    - *Deferred, not cut*: Phoenix-convention role tagging (controller/LiveView/context) — designed,
      then cut after finding a real dedup-ordering risk in the natural implementation; left for
      Phase 3 as a render-time derivation instead (matching RFC 0075's Data Domains pattern).
  - [x] **Phase 2 — `package.json` dependency extraction** — RFC 0082 / `devlog_85`. New
    `PackageJsonAnalyzerPass`: real `Custom("Technology")` objects + `DependsOn` edges from
    `dependencies`/`devDependencies`, pure JSON parse, no new parser crate. Live-verified against
    the real analytics project: 4 real manifests, 76 real `Technology` objects, 92 real
    `DependsOn` edges; spot-checked `react` directly via `ekl` (real object + real edge from
    `assets/package.json`'s real `File` object, both confirmed in the final committed ledger).
    `Architecture.md`'s `## Technology Inventory` now lists all 76 real packages with real
    per-manifest attribution.
    - *Real anomaly investigated, not a Phase 2 bug*: `compile` logged a growing count of
      transient `SEM002 unknown from-id` warnings (3379 → 3879 → 6331 across three consecutive
      cycles against this same long-lived workspace) — confirmed as a further live recurrence of
      RFC 0076 Finding 6 (already tracked above), not something this phase introduced; the
      specific flagged object/edge both resolve correctly post-`commit`.
  - [x] **Phase 3 — real System Decomposition view (Backend/Frontend/Database layers)** — RFC
    0083 / `devlog_86`. New `layer_classification.rs`: convention-based `classify_path` (backend/
    frontend language extensions, `package.json` as an always-frontend signal), with a real
    `[[architecture.system-decomposition.overrides]]` escape hatch in `ekos.toml` (same
    first-glob-match-wins shape RFC 0031's `[recover.sql.dialect-rules]` already established). New
    `## System Decomposition` section in `render_architecture`, right after `## System Context`,
    reusing `render_graph_svg` (RFC 0073) completely unmodified. Cross-tier edges only drawn when a
    real `DependsOn`/`ReadsFrom`/`WritesTo` relationship justifies one; honestly absent otherwise
    (true for this project today — Phase 6's job). Live-verified against the real analytics
    project: Backend (1232 files), Frontend (324 files), SQL Database (57 tables), rendered as a
    genuinely readable 568×80px SVG — the direct fix for the complaint that started this whole
    plan.
  - [x] **Phase 4 — diagram-quality fixes** — RFC 0084 / `devlog_87`. `layer_nodes`'s topological
    DAG layering left unchanged; new visual-only row-wrapping (`wrap_layer_into_rows`, 8
    nodes/row) so a wide layer becomes multiple rows instead of one unreadable wide row. New
    standalone `crate-topology.svg` (reusing `render_graph_svg` unmodified, same shape as System
    Context's own SVG). Component View's crate-with-no-matching-rollup case now named and counted,
    not silently dropped. Live-verified against EKOS's own self-dogfooded ledger (the analytics
    project has zero `Crate` objects at all — Elixir/Phoenix, no `Cargo.toml` — so these three
    fixes needed a real Rust workspace to exercise): System Context's real 46-node diagram now
    renders as a multi-row 1488×470px SVG instead of the previously-reported unreadable single-row
    8296×190px; `crate-topology.svg` is new and real (44 crates); Component View now names
    `ekos-benchmark, ekos-integration-tests` explicitly instead of silently omitting them.
    - *Deferred, not cut*: standalone SVGs for per-object neighborhood diagrams and `render_api`'s
      per-relationship-kind graphs — a different shape of work (many small per-object/per-kind
      SVGs vs. one whole-workspace SVG per section) with much lower marginal readability payoff
      than the three items shipped; left for a future increment if real usage shows it's needed.
  - [x] **Phase 5 — real JS/TS decomposition** (`javascript_analyzer.rs`) — RFC 0085 / `devlog_88`.
    `oxc_parser` chosen over `swc_ecma_parser` after a real live comparison (crates.io/docs.rs
    metadata fetched, not assumed) — MIT license, single-call API, native TS/JSX/TSX, pinned to
    `=0.133.0` (latest 0.146 needs rustc 1.95, newer than this workspace's 1.93). Real
    `Custom("JsModule")`/`Custom("JsSymbol")` objects, real `Contains`/`DependsOn` edges, flat
    `File → Symbol` containment (no Elixir-style two-level fix needed). Found and fixed a real bug
    live: 18/291 real files failed to parse — all real `.js` files containing real JSX (`.js`
    doesn't get JSX enabled by extension alone); fixed by forcing JSX on for JavaScript source
    types while deliberately leaving TypeScript's `.ts` non-JSX (real `<T>expr` generic-assertion
    ambiguity). Live-verified: 291 real files, 434 real `JsModule`s, 851 real `JsSymbol`s, 99.3%
    parse success after the fix (2 real remaining failures are a real, uninvestigated gap in the
    pinned older `oxc_parser` version's own TS grammar coverage, not an EKOS bug).
    - [ ] **The rustc-version blocker on the `oxc_parser` pin is gone (workspace toolchain is now
      1.98, past the 1.95 the newer oxc needed) — but re-investigated 2026-09-04 (tech-debt
      paydown planning pass) and the unpin itself is NOT a trivial bump.** Between 0.133.0 and
      latest (0.148.0 confirmed to exist on crates.io), `oxc_ast::ast::ExportNamedDeclaration`
      dropped its `declaration`/`source`/`with_clause` fields entirely (confirmed by diffing the
      vendored struct definitions directly) — a real breaking AST restructuring, not a mechanical
      rename; `javascript_analyzer.rs`'s declaration-form named-export detection
      (`export function foo() {}`) reads `decl.declaration` and would need to migrate to whatever
      now carries that information (not yet identified — needs its own investigation into oxc's
      new export-representation shape, likely via `ModuleRecord` or a restructured `Statement`
      variant, before writing a fix). `ParserReturn.errors` also renamed to `.diagnostics`
      (trivial, separately confirmed). Attempted live 2026-09-04, reverted rather than guessing at
      the new AST shape under time pressure — this touches the same export-detection logic behind
      the live-verified 99.3%/434-JsModule numbers above; a wrong migration could silently
      regress it with nothing to catch it. Real follow-up, not a quick win — needs a dedicated
      pass with its own tests against the new AST shape before landing.
  - [x] **Phase 6 — real cross-tier edges (stretch)** — RFC 0086 / `devlog_89`. Backend→Database
    shipped: extended `elixir_analyzer.rs` (not a new pass) to detect real `use Ecto.Repo,
    adapter: Ecto.Adapters.X` declarations, emitting a real `Custom("Technology")` object +
    `DependsOn` edge, reusing `dependency_analyzer.rs`'s own "PostgreSQL" naming convention for
    cross-analyzer identity. `docs-gen` extended with real `Contains`-based one-hop layer
    inheritance (edge resolution only, never inflating displayed file/table counts) and a
    database-adapter-Technology bucket that routes into the same real `layer_sql`/
    `layer_clickhouse` node a matching `Table` would use — honest `"(config only, no tables
    compiled)"` label when a real adapter exists with zero real compiled tables behind it (true
    for this project's ClickHouse side today). Found and fixed a real duplication bug before
    shipping: the real analytics project's 5 separate ClickHouse-adapter Repo modules would have
    each re-pushed a duplicate "ClickHouse" object without extending the existing cross-file dedup
    condition. Live-verified: 6 real ClickHouse-adapter modules and 3 real Postgres-adapter
    modules all resolve to one real object per database (confirmed via `ekl`, no duplication);
    `Architecture.md`'s `## System Decomposition` now draws real `Backend → SQL Database`/
    `Backend → ClickHouse Database` arrows — the plan's first real cross-tier relationship line.
    Frontend→Backend (route/fetch-call matching) stays deliberately unattempted, per the plan's
    own original lower-confidence scoping — not cut, never in this phase's real scope.

  **Plan complete.** All 6 phases (RFC 0081-0086, devlogs 84-89) shipped, tested, and live-verified
  against the real analytics project and/or EKOS's own self-dogfooded ledger. Real backend
  (Elixir) and frontend (JS/TS) decomposition, real npm/database dependency data, a real System
  Decomposition view with real cross-tier edges, and the diagram-readability bugs that made the
  original complaint's System Context view unreadable are all fixed.

- **"Real Descriptions, Purpose, and Links Throughout Generated Documentation" plan**
  - [x] **Phase 1 — real doc-comment extraction (Rust/Python/Elixir/JS-TS)** — RFC 0087 /
    `devlog_91`. All four real decomposition analyzers now extract a real `"description"` property
    from human-written source documentation (`///` doc comments via `syn`'s `#[doc]` attributes,
    PEP 257 docstrings, `@moduledoc`/`@doc`, JSDoc via `oxc_parser`'s comment classification) —
    never fabricated, property absent entirely when the source has none. 18 new tests across the
    four analyzers, all passing.
  - [x] **Phase 2 — entity-page rendering** — RFC 0087 / `devlog_91`. `docs-gen` promotes the real
    `"description"` property into the entity page's Definition section (Markdown + HTML), with an
    honest "Not documented in source" fallback when absent; relationships also regrouped by real
    structural meaning (`"Based on"` for the `Contains` parent, direction-grouped otherwise) rather
    than raw kind. New `docs-gen` render tests, all passing.
    - Full workspace gate (`build`/`test`/`clippy -D warnings`/`fmt --check`) clean. Live-verified
      against the real analytics project with a full clean rebuild: `Plausible.SentryFilter`'s real
      `@moduledoc` text renders correctly on its entity page; `Plausible.Auth.Password` (genuinely
      undocumented in source) renders the honest fallback. Also reconfirmed devlog_90's two bug
      fixes (identity over-merge, `docs-generated/` contamination) still hold on a fresh rebuild.
    - *Process note*: live-verification itself nearly reintroduced devlog_90's contamination bug
      under a new name (`docs generate --output doc` instead of the already-ignored
      `docs-generated`) — caught before any real build re-ran; see `devlog_91`'s Knowledge
      Captured for the generalizable lesson.
  - [ ] **Phase 3+ ("Links")** — not yet scoped: cross-linking between related entities beyond the
    existing relationship list (e.g. inline references from prose/description text to other entity
    pages). Deferred until real usage against a live project shows what's actually missing, per
    this project's own just-in-time RFC convention.
  - [x] **Phase 4 — LLM-backed compile-time descriptions (modules, subsystems, symbols, and
    project-level Purpose/Architecture-style)** — RFC 0088, filed + implemented 2026-08-23
    (`devlog_93`). Real, evidence-grounded `ai_overview`/`ai_usage`/`ai_comment_check` properties,
    persisted at `commit` time (not regenerated at every `docs generate` the way `--prose` is),
    for every `Module`/`Rollup`/`Crate` **and every `Symbol`** with a real compiled `source_span`
    (Rust/Elixir so far — Python/JS deferred, a real, honest, tracked gap, not silently smoothed
    over) — per-symbol scope folded into this RFC's own implementation at the user's explicit
    request. New `ai_comment_check` (`"consistent"`/`"stale"`/`"incomplete"`) is the concrete
    answer to the user's own framing (kept verbatim in the RFC) that a comment being present isn't
    a reason to skip it; RFC 0087's real `description` property is never overwritten, only
    supplemented. Design correction found *before* writing code (reading `semantic`/`ledger`
    source directly, not assumed): this runs as a post-`commit` step against `&dyn KnowledgeStore`
    (`commit_rollups`/`commit_data_lineage`'s own architectural slot), not a `CompilerPass` — this
    pipeline's ledger versions whole objects, not patches, so a bare partial-object write could
    have silently regressed real structural properties another pass wrote. Opt-in
    (`[llm-description]`, `scope` defaults to the cheaper `"modules"`), cost-gated (`ekos commit
    --yes` to skip the confirm prompt), same UX `--prose` already established. Live-verified real,
    zero-API-cost end-to-end against a real local Ollama model (`llama3:latest`): real grounded
    overviews on documented and undocumented symbols alike, real `Architecture style` populated,
    `Purpose` honestly left uncomputed when no real README existed to ground it. Two real bugs
    found and fixed by that live run (neither caught by 17 passing unit tests): a `File`-path
    resolution gap in multi-`[observe] paths` workspaces (the real analytics project's own shape),
    and a pre-existing Ollama model-selection bug (`from_env` vs. `from_env_with_model`) this
    session's own new code had copied from `docs.rs`/`marketing.rs` — both still have it,
    flagged but not fixed (out of this session's scope). Still deferred: the `Risk` KIR kind +
    `## Major risks`, `## Architecture confidence` from a real LLM judgment, Python/JS
    `source_span` capture.

- **Real gaps found live 2026-08-23 analyzing the analytics project's backend, fixed same session**
  (`devlog_92`):
  - [x] `elixir_analyzer.rs`: a multi-target `alias X.{A, B}` form (single-line or wrapped across
    several real lines, `mix format`'s own common shape) was creating one phantom `DependsOn` edge
    to the bare shared prefix (never `defmodule`'d anywhere — a real contentless entity page)
    instead of real edges to each real leaf module. Fixed via a new pre-scan
    (`prescan_multi_alias_targets`), 2 new tests, live-verified against the real analytics backend.
  - [x] `docs-gen`'s `## Component View` always said "no crate directory matched" for any non-Rust
    workspace (zero `Crate` objects ever compile without a `Cargo.toml`) — now falls back to
    listing real compiled `Rollup`s directly when no `Crate`s exist, clearly labeled as a fallback.
  - [x] `## System Decomposition` was summary-only (aggregate file counts per layer, no drill-down)
    — new `### Layer Breakdown` subsection lists which real `Rollup` contributes how many files to
    each layer; a rollup with real members in more than one layer (live-confirmed real case:
    `priv/tracker/js/p.js`, a compiled frontend asset inside an otherwise-backend `priv/`) is
    listed honestly under every layer it actually touches.

- **Real gaps found live 2026-08-23 implementing RFC 0088, fixed only where in scope**
  (`devlog_93`):
  - [x] `llm_description.rs`: `File.name` is relative to its own `[observe] paths` entry, not the
    workspace root, in any multi-path workspace — reading a real source file needs the real
    `"project"` property (RFC 0079) joined back on first. Fixed (`real_file_path`); found by a
    real live run reporting 0 described objects despite real `source_span` data being present.
  - [x] `commit.rs`'s own new Ollama provider selection fixed to use `from_env_with_model`
    (`config.llm.model` was being silently ignored, always falling back to the hard-coded
    `llama3.1:8b` default).
  - [x] **Fixed 2026-09-27** (the model half had already been fixed; the provider half had not —
    both copies never routed `provider = "openai"`, building an `AnthropicProvider` from the
    OpenAI-compatible key). Both now call `recover::build_llm_provider_strict`. Original note:
    `docs.rs::select_llm_provider_for_prose` and
    `marketing.rs`'s equivalent have the exact same `from_env` (not `from_env_with_model`) bug;
    `recover.rs` already has the correct fix. `--prose` and `ekos marketing publish` against a
    configured non-default Ollama model silently use the wrong model today. Out of RFC 0088's own
    scope to fix; tracked here so it isn't rediscovered from scratch. **Live-reproduced 2026-08-31**
    demoing real `docs generate --layout solution-architect --prose --yes` against this repo's own
    ledger: with `[llm] model = "llama3:latest"` configured but no locally-pulled
    `llama3.1:8b` (the hardcoded default this bug falls back to), the findings-memo prose call
    failed with a real `api error 404: model 'llama3.1:8b' not found` — handled gracefully (a
    printed warning, deterministic findings kept, not a crash), but confirms the gap is real, not
    theoretical. Setting `OLLAMA_MODEL=llama3:latest` (the env-var override `from_env` does check)
    worked around it for the demo and produced real grounded prose.
  - [x] **A different, adjacent bug found and fixed the same day**: `ekos docs generate --layout
    curated --prose` silently ignored `--prose` entirely — `generate_curated` takes no
    `prose`/`yes` parameters at all, so the flag was accepted but did nothing: byte-identical
    output with or without it, no warning, no error. Only `--layout objects` and `--layout
    solution-architect` ever actually wired `--prose` through. Fixed by rejecting `--prose` for
    `--layout curated` with a clear error (`--prose is not yet supported for --layout curated —
    use --layout objects or --layout solution-architect`) instead of pretending to honor it —
    matching `select_llm_provider_for_prose`'s own stated contract ("a user who asked for it wants
    real output or an honest failure, not silent placeholder prose"). Building real per-page
    prose for curated (project-wide overviews, a different grounding shape than the existing
    per-object case) is a separate, unscoped feature, not attempted here. New test
    `generate_curated_with_prose_errors_clearly_instead_of_silently_ignoring_the_flag`.

- **Real gap found live 2026-08-23 testing RFC 0088 against a real, deliberately small subsystem
  scope (`lib/plausible/auth`, 15 files) — fixed at its actual source, not worked around a second
  time** (`devlog_94`):
  - [x] `build.rs`'s RFC 0079 `project_key` (the mechanism that lets a real disk read reconstruct
    a `File` object's real directory prefix) was only ever written when `[observe] paths` listed
    *more than one* entry — conflating "the truly common `paths = ["."]` case" with "a single
    scoped subdirectory" (`paths = ["lib/plausible/auth"]`, or this repo's own `paths = ["src"]`
    test fixture), where a real, non-empty prefix exists but was silently dropped with no property
    left to recover it. Fixed: `base != cwd` replaces the entry-count check — still empty for the
    real `paths = ["."]` case (no id migration), now also correct for a single non-`"."` entry.
    Found by RFC 0088's own real symbol descriptions reporting 0 described despite real compiled
    `source_span` data existing — the analytics project's own real backend-only config (8 observe
    path entries) never triggered this, only a smaller, more targeted real scope did.

- **Two more real bugs found running RFC 0088 at real, full scale (1,066 real modules, not a small
  test subset) against the real analytics backend** (`devlog_95`):
  - [x] `plugins/file/src/lib.rs`: a single bare *file* (not directory) used as its own
    `[observe] paths` entry — a real, already-used shape (this project's own backend-only config:
    `mix.exs`, `mix.lock`, `README.md`, `CHANGELOG.md`, all four) — got a silently empty
    `name`/`path`, since `WalkDir::new(root)` yields exactly one entry equal to `root` itself when
    `root` is a file, and stripping a path from itself leaves `""`, not an `Err` the existing
    fallback caught. Fixed: falls back to the file's own basename. Found live: `Architecture.md`'s
    new `Purpose` field read as a real but wrong document's content.
  - [x] `llm_description.rs`'s `describe_project`: README detection was a loose
    `.contains("readme")` substring match — matched a real vendored file
    (`ua_inspector/ua_inspector.readme.md`, a real upstream license file this project bundles)
    ahead of the real top-level README. Fixed: `is_real_readme_name` matches only a basename whose
    own stem equals `readme` exactly.
  - Live-verified: the user's own flagged real page, `PlausibleWeb.RequireAccountPlug`, now has a
    real, accurate AI-Assisted Overview (1,062/1,066 real modules described, 4 errors, real local
    `llama3:latest`, zero API cost, ≈2h40m real elapsed time for the full backend at
    `scope = "modules"`).
  - [x] Sibling bug: the `plugins/file` fix above only fixed `File`-kind objects — the real
    `README.md` `Document` object (produced by `plugins/localdocs`, what `describe_project` actually
    reads) was still empty-named afterward. Grepped the whole codebase for the same
    `WalkDir::new(root)`/`abs_path.strip_prefix(root)` pattern and found it independently duplicated
    in **six more** Observer plugins: `localdocs`, `pentaho`, `javascript`, `python`, `elixir`,
    `rust` — none exercised against a bare-file `[observe] paths` entry before now.
    `crates/simulation/src/ingest.rs` already had a comment documenting this exact bug class as a
    known workaround (always scan the whole directory, never a single file) without ever
    root-causing/fixing the underlying plugins. Fixed identically in all six, one new regression
    test each. Full workspace gate re-run clean: `cargo fmt`, `build --workspace`,
    `clippy --workspace -- -D warnings`, `test --workspace` (all green), `tests/integration` (3/3).
    Not yet re-verified live against the real analytics backend end-to-end (next: fresh full
    `[llm-description]` re-run, ~2-3hr real cost, since a fresh ledger drops all cached
    `ai_evidence_hash` hits).

- **Re-verified the sibling-plugin fix cheaply against a small real scope instead of the full
  ~2-3hr backend run** (`analytics/lib/ip`, 2 real Elixir modules + `README.md`) — confirmed
  `README.md` resolves correctly for both `File`/`Document` kinds and `Architecture.md`'s `Purpose`
  reads the real project purpose. This surfaced two more real, previously-undiscovered gaps
  (`devlog_96`/`devlog_97`), both fixed, tested, and pushed:
  - [x] `elixir_analyzer.rs`'s `extract_doc_comments` only matched `@doc` when `def`/`defp` was the
    *literal next source line* — any `@spec` (the standard, near-universal real Elixir convention:
    `@doc` above `@spec` above `def`) or blank line in between silently broke the match. Every
    public function's real doc comment in `lib/ip/tools.ex` was lost before this fix. Fixed: skips
    blank lines and single-line `@spec ...`/`@spec(...)` lines before keying the match. 2 new tests,
    all 261 `ekos-recovery` tests pass.
  - [x] RFC 0089 (new, filed + implemented): symbol/module entity pages never showed which real
    file they're defined in — `"Based on"` only ever renders the *immediate* `Contains` parent (a
    symbol's module, not the file two hops up). Added `resolve_defining_file`/
    `build_contains_parent_map` (real graph walk, zero LLM) and a `**Defined in:** \`file\` (lines
    X–Y)` line under `## Definition`, wired into both `docs generate` layouts. Renders file-only
    when no `source_span` exists (e.g. a multi-clause function whose spannable clause never got
    captured), and nothing at all when neither resolves. 5 new `ekos-docs-gen` tests.
  - Full workspace gate (`fmt`/`build`/`clippy -D warnings`/`test --workspace`) and
    `tests/integration` clean after both fixes; live-verified on the real generated pages.

- **First real analysis of a new project this session (`pdf-reader/backend/app`, real FastAPI/
  PyMuPDF/Tesseract, 15 files) surfaced a real RFC 0088 gap for Python specifically** (`devlog_98`):
  - [x] `python_analyzer.rs` never captured `source_span` (Rust/Elixir only at RFC 0088's own
    launch) — every `PythonSymbol` was silently, honestly skipped by `llm_description.rs` regardless
    of `[llm-description] scope`, with nothing surfacing why. Fixed: `line_number`/`item_span` (byte
    offset via `rustpython_parser::Ranged` → 1-indexed line, since Python has no `syn::LineColumn`
    equivalent) wired into both `add_symbol` call sites (`FunctionDef`/`ClassDef`). 4 new tests, all
    21 `python_analyzer` tests pass, full workspace gate + `tests/integration` clean.
  - Most of `pdf-reader`'s real route-handler/service functions genuinely have no docstring —
    `## Definition` correctly stays "Not documented in source" for those; this fix only unblocks the
    separate, opt-in `## AI-Assisted Overview` section from running for Python symbols at all.

- **RFC 0090 (filed and implemented same-day, 2026-08-24): `--layout solution-architect`, a
  team-facing `docs generate` bundle** — `devlog_99`:
  - [x] `render_dependency_risk_report`/`render_onboarding_guide`/`build_findings_evidence`+
    `render_findings_memo` (new `ekos-docs-gen` functions) and `generate_solution_architect`/
    `enrich_findings_memo` (`crates/cli/src/commands/docs.rs`) — `DependencyRiskReport.md` (real
    `Crate.version`/npm `version_spec`/`dev_dependency` versions, `DependsOn` fan-in concentration
    ranking, an honest "CVE/license data not available" section), `OnboardingGuide.md` (real
    `Crate.path` repository layout, link-through to `Architecture.md` for CI/CD and subsystem
    detail rather than re-listing it), and `FindingsMemo.md` (real `ArchitectureGap` objects +
    undeclared crate versions + doc-comment coverage gaps, grouped by kind; `--prose` layers an
    LLM executive summary *above* the deterministic list, never replacing it — reuses the existing
    `--prose`/`--yes` flow, no new flags). 18 new `ekos-docs-gen` tests + 5 new `crates/cli` tests,
    full workspace gate clean, `tests/integration` 3/3.
  - Live-verified against this repo's own real committed ledger: real crate names/fan-in counts
    (`serde_json` 132 dependents), and a real, honestly-surfaced finding (`1625/1625 RustSymbol`
    objects with no captured `description`) cross-checked against this repo's own already-generated
    `doc/entities/rustsymbol/re/render-readme.md` — confirmed a genuine gap in this ledger snapshot
    (predates or wasn't recommitted since RFC 0087's doc-comment capture), not a bug in the new
    code. `--prose` path verified via `MockLlmProvider` + the no-credentials error path only (no
    `ANTHROPIC_API_KEY` in this environment), matching `--layout objects --prose`'s own existing
    test-coverage convention. See RFC 0090 for the three open-question decisions (Findings
    evidence lives in `docs-gen`+CLI, not `recovery`; one bundled layout reusing existing flags,
    not new `--sections` flags; no speculative `vulnerabilities` field reserved) and explicit
    non-goals (CVE feeds, git churn/hotspot, coverage %).

- **Real redaction false positive found live against `pdf-reader`, 2026-08-24** (`devlog_100`):
  - [x] `ekos_common::redaction`'s generic `api_key|secret|...=value` pattern matched a real,
    legitimate keyword argument referencing a config value (`api_key=settings.azure_openai_api_key`
    in `services/ai_service.py`), truncated its match at the first `.` (outside the old char class),
    and spliced a colon-bearing `[REDACTED:...]` placeholder mid-expression — corrupting the file
    enough that it failed to parse and silently dropped all 8 of its real functions from the ledger,
    with no signal beyond a buried `recover.log` warning line. Fixed: the value char class now
    includes `.`, and a match whose captured value is a dotted chain of plain identifiers (a code
    reference, not a secret literal) is left untouched entirely. 2 new `ekos-common` tests, full
    workspace gate clean.
  - Two more real gaps found while assembling a combined system diagram for `pdf-reader`
    (documented this session, first one since fixed 2026-08-25 — see below): (1) [x]
    `python_analyzer.rs`'s `add_import` never resolved `from package import submodule` to the
    submodule, only the package — so `from app.services import ai_service` compiled as
    `DependsOn → app.services`, coarser than the real source. Fixed, `devlog_105`. (2)
    [x] `RelationshipKind::Extends` (class inheritance) had zero producers across every
    analyzer and zero `docs-gen` consumers — the real blocker behind wanting an auto-generated
    class-level architecture diagram. RFC 0092 filed and implemented 2026-08-25, see below
    (`devlog_108`).

- **RFC 0079's `project_key` fix (2026-08-23, `build.rs`) never propagated to `recover.rs`'s own
  duplicate copies of the same logic — found live, 2026-08-24** (`devlog_101`):
  - [x] `dependency_analyzer.rs` never applied project-id qualification at all (a bare, unqualified
    `file_kir_id(rel_path)`, with `rel_path` relative to `cwd` besides), so every `DependsOn` edge
    it emitted pointed at a `File` id that only ever existed in a `paths = ["."]` workspace —
    silently orphaned relationships (`SEM002: unknown from-id`) and a `## Technology Inventory`
    that could detect a technology but never resolve which file used it. `package_json_analyzer.rs`
    had the same `cwd`-relative-path bug plus a second, independent one: its `recover.rs` collection
    loop still used the pre-fix `observe_paths.len() > 1` condition. New shared
    `ekos_common::project::project_key_for_base` (matching `build.rs`'s real `base != cwd` rule) is
    now the single source of truth `build.rs` itself calls too, plus fixes to both `recover.rs`
    collection loops and `dependency_analyzer.rs`'s id computation. 4 new tests, full workspace gate
    clean. `crate_topology_analyzer.rs`/`cicd_analyzer.rs` had the identical bug class, closed
    2026-08-25 — see below (`devlog_104`).
  - [x] Separately, `dependency_analyzer.rs`'s `PATTERNS` table gained an `OpenAI API` row (no AI-
    provider SDK had a row at all) — named to avoid a real, live-found identity conflict: a bare
    `"OpenAI"` Technology name case-insensitively collides with the `PythonModule` object the same
    `import openai` also produces, and `ekos resolve` correctly refuses to silently merge across
    kinds.
  - Live-verified against `pdf-reader` (`paths = ["backend/app/api"]`): before the fix, `##
    Technology Inventory` showed `used by: _no linked files_`; after, `used by: ai.py`. A real,
    separate discrepancy noted but not chased: `compile.log`'s `SEM002` warnings still fire on ids
    that now resolve correctly via `ekos query object` — `resolve`'s own stage reports 0 conflicts
    and correct counts, so `ekos_semantic`'s compile-time validation appears to check against a
    narrower object set than what actually lands in the ledger. Rendered output is correct either
    way, so left for a future session.

- **Four more real docs-gen gaps found live against `pdf-reader`'s whole-project scope
  (`backend`+`frontend`+`README.md`), fixed same-day, 2026-08-25** (`devlog_102`):
  - [x] `system_context_graph` (`docs-gen/src/lib.rs`) required a `Custom("Crate")`-origin
    `DependsOn` edge — always empty for any non-Rust project regardless of real `Technology`
    data. Fixed: accept any origin when no `Crate` objects exist, matching `## Technology
    Inventory`'s existing behavior; strict Crate-only requirement preserved when Crates do exist.
  - [x] `group_key_for` (`semantic/src/rollup.rs`) treated a `"project"` property as a terminal
    group key, collapsing every file under one `[observe] paths` entry into one flat rollup
    regardless of real subdirectory structure. Fixed to combine `project` + depth-limited `path`.
    **Caught a real off-by-one in the first attempt via live re-verification**: `depth` (default
    3) is calibrated for a workspace-root-relative path; a project-relative path is already one
    level shallower, so `depth - 1` is the correct sub-depth — without it, `take(depth)` on a real
    3-segment project-relative path (`"app/api/ai.py"`) grabbed the filename itself, producing
    zero rollups. A new regression test now uses the real default depth and real path shapes
    specifically because the first test (using a smaller hand-picked depth) passed while the real
    call site still failed.
  - [x] `## Crate & Workspace Topology` had no non-Rust fallback; `## Component View` already did
    (found live once before, 2026-08-23, a different real project) but it was never mirrored into
    this sibling section. Factored the shared fallback into one function both sections call now.
  - [x] `describe_project` (RFC 0088) produced self-referential "purpose" text for a real project
    on a weak local model — mitigated (not guaranteed-fixed) with a real `workspace_name` prompt
    anchor and an explicit anti-self-reference instruction. Live-verified improvement (stopped
    describing EKOS itself), then found a *second* real bug while re-verifying: with two
    legitimate `README.md` files in scope (project root + `frontend`'s unmodified Vite scaffold
    template), a bare `.find()` picked whichever came first in iteration order. Fixed with a
    path-depth preference — then found, re-verifying *that* fix, that both real README.md Document
    objects have zero path separators (one from being observed via its own single-file `[observe]
    paths` entry, one from being the immediate child of the `frontend` entry), so the depth
    preference can't break the tie; only one `Custom("Document")` object named `"README.md"`
    survives in the ledger despite both files being real and processed — misdiagnosed at the time
    as a `local_docs_analyzer.rs` id-collision; [x] root-caused and fixed 2026-08-25, see below
    (`devlog_106`) — it was never an id collision, `DefaultResolver` was missing `Document` from
    its blanket kind-exclusion list (the depth-preference fix is kept regardless — real, harmless
    improvement for the general case).
  - Also found live: 5 real identity conflicts in the whole-project ledger —
    `react`/`vite`/`react-router-dom`/`pdfjs-dist`/`@vitejs/plugin-react` each exist as both a
    `Technology` (`package_json_analyzer.rs`, one per declared npm dependency) and a `JsModule`
    (the JS/TS structural analyzer, one per real import) object. Same cross-kind name-collision
    shape as the earlier `openai` case, but here it's each analyzer's own default behavior
    colliding, not one pattern-table row to rename. [x] RFC 0093 filed and implemented 2026-08-25
    — see below (`devlog_109`).
  - 15 new/updated tests, full workspace gate clean, `tests/integration` 3/3. Live-verified through
    4 full `.ekos/` rebuild cycles against `pdf-reader`'s real whole-project ledger: `## System
    Context` lists all 12 real technologies; `## Subsystems`/`## Component View`/`## Crate &
    Workspace Topology` show 7 real per-directory rollups instead of 2 flat blobs.

- **RFC 0091 (filed and implemented same-day, 2026-08-25): SQLAlchemy ORM model recognition** —
  the last previously-deferred `pdf-reader` gap, resolved on request (`devlog_103`):
  - [x] `python_analyzer.rs`'s existing `ClassDef` handling now also recognizes a real SQLAlchemy
    declarative model (`__tablename__ = "..."` present) and compiles a real `ObjectKind::Table`
    object (real column names + best-effort `data_type` hints + real `ForeignKey` edges resolved
    within the same file) alongside its existing, unchanged `PythonSymbol` object. Reuses
    `sql_analyzer.rs`'s exact `columns`/`ForeignKey` property/id conventions, so a small companion
    `docs-gen::render_data_architecture` fix (real column names were compiled but never rendered,
    for *either* origin) needed zero origin-specific branching. Python/SQLAlchemy only — Django/
    other ORMs/languages are real, deferred extensions, not attempted without a real project to
    verify against. 8 new tests, full workspace gate clean, `tests/integration` 3/3.
  - Live-verified against `pdf-reader`'s real `db/models.py`: 3 new `Table` objects (`documents`,
    `page_cache`, `translation_cache`) with real, correct columns; `## Entity Relationships` now
    renders a real ER diagram matching the real `ForeignKey("documents.file_hash")` in source;
    `translation_cache` correctly shows 0 FK edges (it has none), not force-fit to match its
    siblings. `## Data Architecture`/`## Entity Relationships` were both previously empty/gap-only
    for this project (no raw SQL DDL anywhere in scope) — both now render real content.
  - Caught one real bug via live testing against the actual source rather than a hand-simplified
    fixture: SQLAlchemy allows a bare, uninstantiated type reference (`mapped_column(Integer)`, no
    parens) alongside the called form (`mapped_column(String(64))`) — the first `type_hint`
    implementation only handled the called form.

- **RFC 0079's `project_key` gap closed for `crate_topology_analyzer.rs`/`cicd_analyzer.rs`,
  2026-08-25** (`devlog_104`) — the one item `devlog_101` explicitly deferred for lack of a real
  Cargo/CI-workflow test project:
  - [x] `recover.rs`'s `cargo_manifests`/`cicd_workflows` collection loops, `crate_topology_analyzer.rs`
    (`Crate`/`ArchitectureGap`/`Claim` ids — `technology_kir_id` deliberately left unqualified,
    external crates.io deps are global/shared, not project-scoped), `cicd_analyzer.rs` (`Pipeline`
    ids), and `architecture_reasoning.rs`'s test helper all fixed with the identical
    base-relative-path + `project_key_for_base` pattern `devlog_101` already established. 2 new
    regression tests (real id recomputed and asserted, same shape as `devlog_101`'s precedent), full
    workspace gate clean, `tests/integration` 3/3.
  - Live-verified with a real target since `pdf-reader` has neither Cargo manifests nor CI
    workflows: a scratch `ekos.toml` with `[observe] paths` pointing at two real absolute EKOS crate
    directories (`crates/common`, `crates/kir`) plus the real repo's own `.github/workflows`, run
    through the full pipeline. Independently recomputed both a `Crate` and a `Pipeline` object's
    real id in Python (`uuid.uuid5`) from the qualified-path formula and confirmed byte-for-byte
    matches against the real ledger objects.
  - Same `SEM002` warning-volume discrepancy `devlog_101` flagged reproduced on this run too (still
    not investigated — separate open item below).

- **Python `from package import submodule` now resolves to the submodule, 2026-08-25**
  (`devlog_105`) — second item on the gap-closure list, deferred since `devlog_100`:
  - [x] `python_analyzer.rs`'s `ImportFrom` handling emitted one `DependsOn` edge to the bare base
    module regardless of which names were imported, so `from app.services import ai_service` and
    `from app.services import db_service` collapsed onto the same `app.services` object — losing
    the real distinction the source draws. Fixed: one edge per imported name, qualified
    `<module>.<name>`; a star import (`from pkg import *`) still falls back to the bare module,
    the only real fact available in that case. 1 test updated, 2 new.
  - Live-verified against the exact real line that motivated the gap
    (`backend/app/api/ai.py:7: from app.services import ai_service`, rebuilt whole-project scope):
    `ekos query find "ai_service"` now returns a real `app.services.ai_service` `PythonModule`
    object with a real `DependsOn` edge from `ai.py`'s `File` object; no bare `app.services`
    import-derived object exists anymore.
  - Full workspace gate clean, `tests/integration` 3/3.

- **The "`local_docs_analyzer.rs` id-collision" (`devlog_102`) root-caused and fixed, 2026-08-25**
  (`devlog_106`) — third item on the gap-closure list; it was never an id collision:
  - [x] `DefaultResolver`'s blanket kind-exclusion list (`crates/identity/src/lib.rs`) — already
    covering `Section`/`TransformNode`/`RustSymbol`/`RustModule`/`PythonSymbol`/`PythonModule`/
    `Crate`/`Claim`/`ArchitectureGap`/`ElixirModule`/`ElixirSymbol`/`JsModule`/`JsSymbol`, the
    exact obligation CLAUDE.md's own crate-map names explicitly for every new self-identified
    `Custom(_)` kind — was missing `Custom("Document")`, the ninth kind to hit this exact failure
    shape. Two real, distinct `README.md` files (project root + `frontend`'s Vite scaffold) share
    an *exact* normalized name, so the same-kind 1.0 structural-score fallback pushed them to
    confidence 1.00 — RFC 0063 auto-merges exact matches without review, and `ekos compile`
    silently dropped one of the two real files from the compiled CKM every run. Fixed: `Document`
    added to the list. 1 new regression test, 2 pre-existing tests updated (both had used
    `Custom("Document")` as their own example of a kind the exclusion *doesn't* apply to).
  - Live-verified, including a real methodological trap caught mid-verification: `ekos compile`'s
    own pass-level cache (keyed on upstream content, not the compiling code's version) silently
    served the stale pre-fix CKM after only rebuilding the binary — object counts looked identical
    before/after until specifically cross-checked. `ekos clean` alone then left a second
    inconsistency (`build`'s own re-scan fingerprint isn't cleared with it, so a `clean`+`build` can
    skip re-scanning against a now-empty artifact store). Full `rm -rf .ekos` + `init` was the
    reliable reset. After that: `ekos compile` reports 148 objects (was 147); `ekos query object`
    on both real `README.md` `Document` ids confirms genuinely distinct, correctly-attributed real
    content (the actual project README vs. the actual untouched Vite scaffold text).
  - Full workspace gate clean, `tests/integration` 3/3.

- **`compile.log`'s `SEM002` warning noise root-caused and precisely classified, 2026-08-25**
  (`devlog_107`) — fourth item on the gap-closure list, flagged three prior times
  (`devlog_99`/`devlog_101`/`devlog_104`) without ever being traced:
  - [x] Not a bug in identity resolution — `ekos_semantic`'s CKM validation checks relationships
    against a genuinely narrower object set by architectural design (`File` objects are written
    straight to the ledger by `ekos build`, never through the `KnowledgeArtifact`s the compile
    stage reads; already documented in-line since RFC 0044, just never surfaced in the diagnostic
    text itself). New `CkModel::dangling_relationship_target_ids()` exposes the same set
    `validate()` already computes, as real ids; `compile.rs` (which already has ledger access)
    cross-references them against the ledger's real `File` objects and reports a classified count
    instead of one opaque number. 4 new tests.
  - Live-verified: `pdf-reader`'s 184 raw warnings (23 distinct dangling ids) now report as "22
    expected File-object references ... 1 other(s)". The 1 remaining traced to a *different*,
    already-independently-documented gap (`git_analyzer.rs`'s `OwnedBy` edges point at a synthetic
    commit-subject id, never a real `File` — `docs-gen`'s own `## Ownership` section text already
    names this exact limitation and what a real fix would need) — correctly left unfixed here
    (a scoped, RFC-worthy feature, not a bug), and correctly *not* silently absorbed into
    "expected" by this fix's classification.
  - Full workspace gate clean, `tests/integration` 3/3.

- **RFC 0092 (filed and implemented same-day, 2026-08-25): class inheritance
  (`RelationshipKind::Extends`), Python v1** — fifth item on the gap-closure list (`devlog_108`):
  - [x] `python_analyzer.rs`'s existing `ClassDef` visit (already reused for RFC 0091's
    `__tablename__` detection) now also emits a real `Extends` edge per base class that resolves
    to another real, same-file `PythonSymbol` class (`known_classes` pre-pass, mirrors RFC 0091's
    `known_tables` exactly). An unresolvable base (imported, not locally defined — `BaseModel`,
    `DeclarativeBase`) is honestly left unmapped, same "no fabrication" discipline RFC 0091
    established for `ForeignKey`. Python only — JS/TS `class X extends Y` is the same real shape
    and a legitimate future extension, not attempted without a live target (`pdf-reader`'s
    frontend is entirely functional-component React, no class declarations in scope). 6 new tests.
  - The RFC's first draft wrongly claimed `docs-gen`'s object pages get a dedicated `### Extends`
    section — corrected in place after live verification showed relationships are actually grouped
    into 4 pre-existing structural buckets (`Based on`/`Contains`/`Used in`/`Dependent on`), not
    one section per literal kind; `Extends` lands in `### Dependent on`. The real kind *is* still
    visible with zero `docs-gen` changes, via the same page's Mermaid diagram edge label
    (`Document -->|Extends|-> Base`) — a real, dedicated `### Extends`-style section is left as
    future `docs-gen` work once a second language's worth of real data exists to design it against.
  - Live-verified against `pdf-reader`'s real `db/models.py`: compiled relationship count went
    189 → 192 (the 3 real `Document`/`PageCache`/`TranslationCache` → `Base` edges); `ekos query
    neighbourhood` confirms the real edges and confirms `TranslateRequest(BaseModel)` correctly
    produces no fabricated edge.
  - Full workspace gate clean, `tests/integration` 3/3.

- **RFC 0093 (filed and implemented same-day, 2026-08-25): `Technology`/`JsModule` cross-kind
  conflict false positive** — sixth item on the gap-closure list (`devlog_109`):
  - [x] `DefaultResolver`'s conflict detector flagged every real `Technology`
    (`package_json_analyzer.rs`, declared dependency) that shares a name with a real `JsModule`
    (`javascript_analyzer.rs`, imported specifier) — the expected shape for *every* real JS/TS
    dependency that's both declared and imported, not a genuine ambiguity, and `ekos resolve` (no
    `--force`) refuses to proceed at all when any conflict exists. New
    `is_expected_technology_jsmodule_pair`: excludes exactly a `{Technology, JsModule}` group
    (a third kind still conflicts) where every `JsModule` looks like a real bare package specifier
    (not starting with `.`/`..`/`/`, the same rule Node's own resolution uses) — not a merge, only
    stops the pair being *reported*; a relative-specifier `JsModule` sharing a `Technology`'s name
    still correctly conflicts. 3 new tests.
  - Live-verified against `pdf-reader`'s real whole-project ledger: `ekos resolve` (no `--force`)
    conflict count dropped from 5 to 0 and now exits 0, for the first time all session on this
    project. `compile`/`commit` object/relationship counts unaffected (148/192) — this fix only
    changes conflict *reporting*, not what gets merged or compiled.
  - Full workspace gate clean, `tests/integration` 3/3.

- **RFC 0094 (filed and implemented same-day, 2026-08-25): `Custom("Risk")` KIR kind, Observed
  Concentration Risk v1** — seventh item on the gap-closure list (`devlog_110`):
  - [x] `Architecture.md`'s Executive Summary `**Major risks:**` line had said "not yet computed —
    no `Risk` KIR kind exists yet" since the section was first written. New `Custom("Risk")` kind;
    one v1 rule (an object with 3+ real compiled `DependsOn` dependents — `risk_type: "observed"`
    only, no inference/fabricated severity), computed inside `SemanticCompilerPass::run()`
    (`crates/semantic`, needs the whole-graph `DependsOn` view only available post-resolution),
    kind-agnostic (not `Technology`-only — reused `DependencyRiskReport.md`'s existing render-time
    fan-in computation as a starting point but widened it). 7 new tests.
  - Live-verified against `pdf-reader`'s real whole-project ledger — the positive case turned out
    stronger than planned: widening past `Technology`-only surfaced 11 real `Risk` objects
    (`fastapi.HTTPException`, a shared `app.db.session.get_db` DI helper, a shared frontend
    `../api/client` module, ...), rendered as real content in `Architecture.md`'s Executive
    Summary, no scratch/self-verify scope needed.
  - A real, separate, pre-existing gap found while verifying (not fixed here): `python_analyzer.rs`'s
    `add_import` never attaches evidence to its `DependsOn` edges at all, so a real `Risk` object
    derived from Python-sourced fan-in correctly has zero cited evidence — not a bug in this RFC's
    logic (which correctly forwards whatever evidence exists), a gap in what the underlying edges
    carry. Worth a future session: give `add_import`'s edges the same real evidence citation
    `dependency_analyzer.rs`/`crate_topology_analyzer.rs` already provide theirs.
  - Full workspace gate clean, `tests/integration` 3/3.

- **RFC 0095 (filed and implemented same-day, 2026-08-25): Architecture confidence wired into
  `docs generate`'s Executive Summary** — eighth and final item on the gap-closure list
  (`devlog_111`):
  - [x] `evaluate_architecture` (RFC 0065 Phase 3) already existed and was already used by `ekos
    architecture investigate` — never called from the plain `docs generate` path. Small wiring fix:
    `generate_curated` (`docs.rs`) now calls it and threads a new small local
    `ArchitectureConfidence` struct (`docs-gen`, mirrors `EvaluationReport`, avoids a real
    `ekos-recovery` dependency for this thin rendering crate — matches `LayerOverride`'s own
    precedent) into `render_architecture`. New `evidenced_total` field on `EvaluationReport` lets
    the renderer tell a real score apart from the evaluator's own vacuous `1.0` default (no
    `Crate`/`Claim`/`ArchitectureGap` objects at all — `pdf-reader` today) — renders an honest
    "not meaningfully computed" message instead of a misleading "100% confidence". 7 new tests.
  - **A real, previously-undiscovered bug found live verifying the positive case**: [x]
    `crate_topology_analyzer.rs`'s `dir_to_id` map was keyed by the *bare* manifest directory
    alone, so two crates from *different* `[observe] paths` projects that both have `Cargo.toml`
    at their own entry's root (`dir == ""` — the single most common real shape for a multi-project
    workspace built from standalone crate directories) silently collapsed onto one `Crate` object
    id. A real regression in the RFC 0079 fix `devlog_104` shipped earlier this session — missed
    because that fix's own verification only ever checked one crate's id in isolation, never
    checked whether a *second* crate in the same multi-path scope got a genuinely different one.
    Fixed: `dir_to_id` re-keyed by `(project, dir)`, all 4 use sites updated (including the
    internal path-dependency resolution site, which now correctly pairs a target directory with
    the *declaring* crate's own project — path dependencies never cross a project boundary). 1 new
    regression test reproducing the exact real shape.
  - Live-verified against `pdf-reader` (honest vacuous-case message) and a real scratch 2-crate
    multi-project scope (`crates/kir` + `crates/common`, EKOS's own real crates): after the
    id-collision fix, `Architecture.md` correctly reports "40% (completeness: 0% of 2 crate(s)
    classified..." — 2, not the pre-fix 1.
  - Full workspace gate clean, `tests/integration` 3/3.

- **2026-08-26 (`devlog_112`, no RFC — 4 real bugs found running EKOS's pipeline against its own
  repository for the first time this session)**:
  - [x] **Artifact id computed pre-redaction, data persisted post-redaction** (`build.rs`) — a
    redaction-engine improvement could never retroactively apply to already-observed content, since
    the unchanged raw bytes always re-derive the same (stale) id and `PackArtifactStore::write()`
    is skip-if-exists. Fixed: id now recomputed from the final, already-redacted content right
    before writing. 1 new test.
  - [x] **10 of 11 `recover.rs` artifact-id collectors never deduplicated by target** — only
    `collect_crypto_artifact_ids` had ever been fixed; every sibling (rust, python, elixir,
    javascript, github, clickhouse, confluence, localdocs, pentaho, git) reprocessed every
    historical artifact version forever, a fix-once-not-generalized gap the id-staleness fix above
    made newly visible. Fixed: shared `collect_artifact_ids_for_connector`, recency by real
    `ArtifactMeta.created_at`, all 11 collectors reduced to call it. 2 new tests.
  - [x] **Three independent bugs in `redaction.rs`'s `generic-assigned-secret` pattern**, each found
    only after fixing the previous one exposed the next real parse failure: asymmetric quote
    consumption (a lone trailing `['"]?` could eat a real closing quote with nothing to restore it,
    breaking string-literal syntax), no word-boundary guard (matched as a bare substring inside a
    longer real identifier, e.g. `api_secret` matching mid-token at `secret`), and whole-match
    replacement deleting syntactically-required struct-literal field names/separators. Fixed: a
    symmetric-quote-only alternation, a compound-identifier-aware boundary
    (`(?:[A-Za-z0-9]+[_-])*`), and value-only span replacement. 4 new tests; all 11 pre-existing
    tests unaffected.
  - Live-verified against EKOS's own real, previously-corrupted self-analysis history (not a
    scratch project — the only fix this session that *needed* real accumulated history to surface
    at all): full-repo `redact()` scan across 256+ real `.rs` files (0 broken, was 3), full
    from-scratch `.ekos/` rebuild (687 files, **0 `RUST003` warnings**, was 3). One legacy
    (id, corrupted-data) pair from 2026-08-21 could not self-heal by code fix alone (content-
    addressing's core invariant, once violated for a specific id, is permanent for that id) —
    resolved via a one-time full `.ekos/` reset, not a further code change.
  - Full workspace gate clean (101/101 test groups, 8 new tests), `tests/integration` 3/3.
  - Next: generate full curated + solution-architect documentation for EKOS's own repository now
    that `commit` (with real AI-Assisted Overviews via local Ollama) has run against the fixed,
    freshly-rebuilt ledger.

- **`docs/GAP_ANALYSIS.md` gap-closure plan (2026-08-26): six-RFC sequence for the "Runtime/
  Retrieval" backlog** — user asked to fix the whole Runtime/Retrieval item under "Promoted from RFC
  Non-Goals" above. Planned as RFC A (EKL `AS OF`/`COUNT`/`GROUP BY`) → B (MCP-scoped ledger read
  caching) → C (`ekos ask` streaming) → D (multi-turn `ekos ask` history) → E (`memory/`-path search
  boost) → F (embedding-based semantic search), smallest/most-grounded-first. **Full async
  `KnowledgeStore`/`Runtime` conversion explicitly excluded from this plan** — RFC 0005 already
  evaluated and rejected it for v0 in writing, and re-confirmed still correct (100% sync, both
  backends, 33 real call-site files) rather than blindly redone; revisit only if a concrete future
  consumer (e.g. an async MCP transport) needs it.
  - **Status as of 2026-08-26: 6 of 6 done (A/B/C/D/E/F).** All six are each a real, shipped,
    tested, live-verified increment.
    - [x] **RFC E — RFC 0101, `devlog_118` (2026-08-26).** The "unresolved design gap" the original
      plan flagged (no `memory/` path convention found anywhere in the codebase) turned out to be a
      research gap, not a design gap — the earlier full-repo search only checked `ekos/`'s own
      source tree, never `.claude/skills/memory/SKILL.md` (the real, concrete, already-in-production
      convention: `$WORKSPACE_ROOT/memory`, `<scope>--<type>--<keywords>.md` filenames) or this
      repo's own real, in-production estate-root `/home/legion/PycharmProjects/ekos.toml` (which
      genuinely observes `memory` as its own top-level `[observe] paths` entry today).
      `KirObject::is_under_memory_path` detects both real `[observe] paths` shapes this codebase
      supports (multi-project via RFC 0079's `"project" == "memory"` property; single-path via a
      literal `memory/` prefix on `"path"`) as a real path-segment check, not a substring one.
      `SearchIndex` (tantivy, the RFC 0016 default backend) gets a new `memory_path` field and an
      unconditional 5× boost `Should` clause alongside the existing per-term `Must` clauses — proven
      by a dedicated test to only ever re-rank documents that already matched the query on their own
      merits, never introduce a false positive. Deliberately scoped to `FactLedger` only, not the
      legacy SQLite/FTS5 backend (matches RFC 0097's precedent — real added scope for a backend
      already being phased out by RFC 0016's default-switch policy). A hardcoded convention, not an
      `ekos.toml`-configurable glob, was chosen for v1 — matches the existing architecture of every
      sibling property-key read next to it, and `ekos-kir` has no dependency path back to
      `ekos.toml`'s config types anyway. 6 new tests (4 `ekos-kir`, 2 `ekos-ledger`), full workspace
      gate clean, `tests/integration` 3/3. **Live-verified** against a real scratch workspace
      mirroring this repo's own real estate `ekos.toml` shape: `ekos query find "quadratic"` ranked
      all three memory-derived objects above all three ordinary-project objects, through the real
      CLI.
    - [x] **RFC F — redesigned, then RFC 0100 / `devlog_117` (2026-08-26).** The original
      full-embedding-search plan was replaced, by explicit user direction after a design discussion,
      with a far cheaper first step: RFC 0088 already generates real, evidence-grounded
      `ai_overview`/`ai_usage` prose at commit time — it just was never fed into search.
      `KirObject::indexed_content()` now includes it (zero new infrastructure — no vector store, no
      `EmbeddingProvider` trait, no ANN dependency). **Real bug found and fixed at the same time,
      not filed away**: `FactLedger::index_object` (the RFC 0016 default backend) had its own
      independently-maintained, already-incomplete reimplementation of the indexed-content field
      list — it never included `ocr_text` at all, silently breaking OCR'd-document search on every
      new workspace since RFC 0024 shipped. Fixed at the root by having it deserialize and call the
      real `indexed_content()` instead of a second, drifted copy — the third time this session found
      the identical "logic duplicated across the two ledger backends, one silently stale" bug shape.
      6 new tests, full workspace gate clean, `tests/integration` 3/3. **Live-verified**: a real
      compiled `ai_overview` for a Rust `main` function read "...prints a **greeting message**..." —
      a word absent from the function's own source and doc comment — and `ekos query find
      "greeting"` correctly found it, proving real search-by-concept, not just that the code
      compiles. Full embedding-based search (the original RFC F scope) is not abandoned, just no
      longer attempted first — real usage against this cheaper approach will show whether it's
      needed. A dedicated `search_aliases` LLM property and tantivy's built-in typo-tolerant
      `FuzzyTermQuery` were both named as related, real, smaller future follow-ons and deliberately
      not bundled into this RFC.
    - [ ] **Reframed 2026-09-01 into RFC 0118 — "Compiled-Knowledge Query Engine: SEARCH → QUERY →
      REASON"** (`ekos/docs/rfcs/0118-compiled-knowledge-query-engine.md`, umbrella, Draft). After a
      design discussion the retrieval story was repositioned around EKOS's actual differentiator, the
      Knowledge Compiler: *traditional RAG searches documents; EKOS queries compiled knowledge.*
      Three operations — **SEARCH** (BM25 + vector + entity resolution → RRF-fused ranked objects),
      **QUERY** (direct `fact(entity, attr)` over the existing `FactIndexes` EAV engine + named graph
      ops `dependents`/`path`/… — zero LLM), **REASON** (a Query Planner compiles the NL question into
      a typed `QueryPlan` IR, executes it, assembles a typed `EvidenceSet` with per-item provenance,
      and the LLM *explains* structured evidence instead of interpreting chunks). Design-only; no code.
      Per-phase impl RFCs authored just-in-time: **0119** the `KnowledgeStore::retrieve` seam ·
      **0120** RRF fusion + `ExactName` signal (also improves the RFC 0113 B5 shard-local-IDF merge) ·
      **0121** query understanding (entity resolution + rules-first intent) · **0122** the QUERY
      surface (fact lookup + per-`ObjectKind` fact schema + named graph ops) · **0123** REASON
      (`QueryPlan` + `EvidenceSet` + `AiRuntime` rework) · **0124** surface (EKL `SEMANTIC`, MCP
      `ekos_query`/`ekos_retrieve`, `ekos ask` wiring, `--explain`) · **0125** the vector arm
      (`EmbeddingProvider` + `VectorIndex`) — **gated** on usage data per RFC 0100's stated condition ·
      **0126** eval harness + telemetry (optional). Phases 0–4 are fully offline / zero-LLM. Computed
      staleness/drift (`Custom("Drift")`, code↔doc signature diffing) is deliberately a separate
      future RFC — it was going to be *0127*, but that number was taken by the Web Console umbrella
      (below); its replacement pointer ("0128+") went stale too as 0128-0135 were consumed by the
      Web Console's own phases and RFC 0135's provenance work — **now assigned RFC 0137**
      (allocated 2026-09-04, tech-debt paydown planning pass; not yet authored). (Also noted:
      commit `e8e1ca3` claims an RFC 0117 for the dbt analyzer but no `0117-*.md` was ever filed —
      backfill needed, low priority, `dbt_analyzer` itself shipped per `devlog_143`.)
      - [x] **0119 (Phase 0)** — `KnowledgeStore::retrieve(&RetrievalRequest) -> RankedResults`
        seam, default wraps `find_objects` byte-identically; `Runtime::retrieve`; `AiRuntime` +
        `ekos query find` + MCP + EKL routed through it.
      - [x] **0120 (Phase 1)** — `rrf_fuse` (Cormack RRF, `k=60`) + `ExactName` signal in
        `ledger`; `FactLedger`/`PartitionedLedger`/`DistributedLedger` scored-merge → RRF (also the
        RFC 0113 B5 shard-local-IDF fix). `ekos query find "README"` now promotes the exact match
        on the fact engine, not just SQLite.
      - [x] **0121 (Phase 2)** — `runtime::retrieval::understand()`: mention extraction + fuzzy
        entity resolution (`ResolvedEntity`, Jaro-Winkler ≥ 0.82) + rules-first intent classifier
        (`QueryType` × `StructuralOp`), seeded from `extract_search_terms`.
      - [x] **0122 (Phase 3)** — `KnowledgeStore::fact(entity, attr)` (dotted-path resolver,
        default impl over `get_object`, all backends); `Runtime::fact`/`facts_of`; named graph ops
        `Runtime::dependencies`/`dependents`/`callers`/`related` + `graph_op(StructuralOp, …)`
        dispatch over `trace_impact`/`load_neighborhood`. Fact schema in analyzers +
        `FactIndexes` fast-path deferred (advisory). No CLI/EKL/MCP surface yet (that's 0124).
      - [x] **Full-stack test run + fixes, `devlog_149`** — an autonomous end-to-end run
        (`EKOS_FULL_TEST_PLAN_v2.md`, artifacts `test-runs/run-20260901T160842Z/`) of RFC
        0111/0113 + 0118/0119–0126 + 0013/0115 against a *partitioned* workspace. No BLOCKER; 8
        findings, 3 MEDIUM fixed the same session: **F3** `PartitionedLedger::retrieve` lost
        cross-partition `ExactName` promotion (added the cross-partition arm, matching the gateway);
        **F5** `ekos mcp serve --workspace <dir>` didn't load `<dir>/ekos.toml` (`resolve_config_path`
        helper); **F6** `ekos status`/`ekos ledger status` said "not initialised" on any partitioned
        workspace (added a partitioned/distributed branch). Still open: F2 (`ekos diff` empty for
        very-old `--from`).
        - [x] **F7 — fixed 2026-09-04 (tech-debt paydown planning pass).** "the customer table"
          (singular) missed the `Customers` object; "the Customers table" (plural, exact) resolved
          fine. Root cause: BM25 used tantivy's plain `"default"` tokenizer (lowercase + split, no
          stemming) — "customer" never lexically matched an indexed "Customers". Fixed:
          `name`/`content` fields now use `"en_stem"` — tantivy's own built-in stemming tokenizer,
          pre-registered in every `TokenizerManager::default()`, nothing to hand-roll; `kind` stays
          unstemmed (closed enum-like vocabulary, no value there). **Query-side fix required too**
          (found live, mid-implementation): query terms must be stemmed the same way before
          becoming a `Term`, or a stemmed-at-index-time token never matches an
          unstemmed-at-query-time one — missing this broke *every* search (14 test failures) before
          it was added; the fix fetches the same `"en_stem"` analyzer via
          `searcher().index().tokenizers()` and stems `name`/`content` query terms, leaving `kind`
          on the plain lowercased term. `RFC 0103`'s existing stale-schema self-heal (wipe +
          rebuild on next writable open) covers every existing workspace automatically — no
          migration needed, confirmed by the schema now differing in `TextOptions`, not just field
          names. 2 new direct tests + 1 existing test's expectations updated with reasoning (a
          real, correct recall improvement: `order_items` now also matches "orders" via the shared
          stem, ranked below the exact name match, above content-only mentions).
          **Retrieval eval baseline**: R@10/MRR/nDCG unchanged (confirmed byte-identical via
          `retrieval_eval::tests::print_current`); `intent_accuracy` moved 0.85→0.83 — traced to
          exactly one reference query ("how a customer first gets set up") whose entity resolution
          confidence crossed `classify_intent`'s dominant-entity bar for the first time, arguably a
          *more* correct classification than its recorded label, not a quality regression. Baseline
          re-captured via the file's own documented regeneration command, not silently loosened.
        - [x] **F4 — fixed 2026-09-04 (tech-debt paydown planning pass).** `arm_timings` was always
          `[]` on partitioned + distributed stores. `PartitionedLedger::retrieve`'s own comment
          claimed timing was "already aggregated by the fan-out," but no aggregation code actually
          existed — each partition's real `FactLedger::retrieve` timing was computed and then
          discarded. Fixed: sum `elapsed_ms`/`candidates` per `SignalSource` across partitions
          (the fan-out loop is sequential, so summing is real total wall-clock, not
          double-counted). `DistributedLedger`'s query-worker RPC doesn't carry a worker-internal
          arm breakdown over the wire, so it measures at the gateway boundary instead — wall-clock
          around the fan-out round trip for `Bm25`, local compute time for `ExactName` — real
          measured data, just coarser-grained than `FactLedger`'s own. 2 new tests: one
          multi-partition (`retrieve_aggregates_arm_timings_across_partitions`), one a real
          2-query-worker distributed gateway (`gateway_retrieve_populates_arm_timings`).
        - **F2 — investigated 2026-09-04 (tech-debt paydown planning pass), not reproduced, not
          closed.** Traced `FactLedger::diff`'s window computation (`window_start`/`in_window`),
          `SegmentStore::batches_after`'s `keep` predicate for a `None` cutoff, and
          `PartitionedLedger::diff`'s per-partition merge — all read as correct for a `--from`
          before the ledger's first write. Added 2 regression tests (there were previously *zero*
          tests for `diff` at all): one on a fresh single-segment `FactLedger`, one forcing every
          write into its own sealed segment (`seal_threshold=1`) to exercise the sealed-segment
          scan path specifically — **both pass against current code.** The original report's
          symptom (`Unchanged: 0` too, not just `touched`) points more at `self_counts`/
          `entities_with_attr` returning empty, or `open_store` routing to an empty store entirely
          — closer in shape to F5/F6 (both found in the same run, both root-caused to a
          partitioned workspace's config/state not loading correctly in some code path) than to a
          `diff` math bug. Couldn't confirm without the original multi-invocation, 11-partition
          live workspace. Left open; the 2 new tests are real, standing coverage either way.
      - [x] **0126 (Phase 7), `devlog_148`** — the retrieval eval harness + per-arm telemetry.
        `ekos_runtime::retrieval_eval`: a checked-in graded query set (`reference_queries()`, ~30
        queries × 5 `QueryType`s), a hand-built reference estate (`seed_reference_estate` —
        Northwind tables + FK edges + code modules/symbols with `ai_overview` prose + doc sections)
        and its mock-embedded `VectorIndex` (`seed_reference_vectors`), pure metric fns
        (`recall_at_k`/`reciprocal_rank`/`ndcg_at_k`, unit-tested), `evaluate()` → `EvalReport`
        (Recall@10 / MRR / nDCG@10 overall — over the retrieval-shaped types only — and per type,
        plus intent-classifier accuracy), a `BASELINE` const + `check_regression`. **CI gate:**
        `crates/runtime/tests/retrieval_eval.rs` fails the normal `cargo test` job on a > 2% drop.
        **Scoreboard:** `benchmark/benches/retrieval_eval.rs` prints the table + times
        understand/retrieve (lexical vs hybrid). **Telemetry:** `RankedResults.arm_timings:
        Vec<ArmTiming{source, elapsed_ms, candidates}>`, populated by `FactLedger::retrieve` only
        (bracketed per arm, pure observability — byte-identical hits); surfaced in `ekos_search` /
        `ekos_retrieve` MCP results, lifted into `query_log::LogEntry.arm_timings`, and printed by
        `ekos query find --explain`. Deferred: the optional `contextual_score` identity signal.
      - [x] **0125 (Phase 6), `devlog_147`** — the vector/semantic arm. `EmbeddingProvider` trait
        in `recovery` (`Mock` deterministic-offline / `Ollama` / `OpenAI` / `Cached` disk-cache),
        `build_embedding_provider` mirroring `build_llm_provider`. `ledger::vector::VectorIndex` —
        a `SearchIndex` sibling at `<ledger-dir>/vectors/` (`meta.json`/`ids.bin`/`vectors.f32`/
        `tombstones.bin`/`last_tx`, L2-normalized-at-write brute-force cosine, `f32::from_le_bytes`
        over the bytes — no `bytemuck`/ANN dep), append-on-upsert + `compact()` past 0.3 tombstones,
        `dim`/`model` mismatch self-wipes (RFC 0103). Opt-in `[embeddings]` config (`enabled=false`
        default, same shape as `[llm-description]`); post-`commit` `embed_objects` pass runs last
        (after `run_llm_description`, so it can embed the `ai_overview` prose), incremental by object
        id, single-node only (no-op on SQLite / partitioned). Vector arm in `FactLedger::retrieve` —
        fires only when `req.query_embedding.is_some()` **and** an on-disk index's `dim` matches;
        absent/mismatched → silently skipped, `arms_run.vector=false` (RFC 0119 contract). Surface:
        `ekos query find --mode <lexical|vector|hybrid>`, MCP `ekos_search {mode}` (+ `arms_run` in
        the response), query embedded once in the CLI via `embed_query_blocking`. Distributed:
        `publish_aux("vectors")`/`fetch_aux("vectors")` reuse the `"search"` aux channel — the
        distributed `VectorSearch` RPC and `ekos ask`/EKL `SEMANTIC` vector wiring are deferred
        (RFC 0125b / fast-follow).
        - **Investigated 2026-09-04 (tech-debt paydown planning pass), deliberately not
          implemented this pass — real design surface, not a quick wiring gap.** `ekos ask`'s
          *default* path is `reason.rs::execute`/`exec_node` (`ai.rs`'s legacy `--classic`
          `search_for_question` AND→OR→raw ladder is secondary) — both hardcode
          `RetrievalRequest::lexical` at `reason.rs:321` (`PlanNode::Resolve`) and `:337`
          (`PlanNode::Search`). `ekos-runtime` already depends on `ekos-recovery` (where
          `EmbeddingProvider` lives), so there's no crate-layering blocker, but wiring this in
          correctly means: threading an optional precomputed question-level embedding through
          `AiRuntime::gather_evidence` → `reason::execute` → `ExecCtx` → `exec_node` (a public
          fn signature change, used elsewhere — check callers before touching it); deciding
          whether one embedding of the whole original question gets reused across every
          `PlanNode::Search`/`Resolve` sub-query in a plan (cheap, one call) vs. a fresh embedding
          per node (more accurate, N calls); and doing the equivalent for EKL's separate
          `SEMANTIC` handler (`ekl/src/interpreter.rs:118`, same `RetrievalRequest::lexical`
          hardcode, a different call site entirely). None of this is hard individually, but it's
          real design surface across three call sites, not a one-line swap — deferred to its own
          pass rather than rushed.
      - [x] **0124 (Phase 5), `devlog_146`** — the surface. `ekos ask` compiles the question
        through the REASON planner by default (`--classic` = the old `gather_context` path, implied
        by `--stream`; `--explain` prints the plan + evidence set). MCP `ekos_query` (compiled
        fact/graph answer, no LLM) + `ekos_retrieve` (plan + evidence + understanding, no LLM);
        `ekos_search` gains `limit`. EKL `SEMANTIC 'text' [LIMIT k]` — retrieval as a candidate
        set (rejects `FROM`/`AS OF`/`COUNT`/`Relationship` at parse time). `ekos query find
        --explain`. `AiRuntime::reason_with_history`. Also fixed a pre-existing `tests/integration`
        build break from commit 2896481 (`compile_worker_run` 5th arg).
      - [x] **0123 (Phase 4), `devlog_145`** — `runtime::reason`: the Query Plan IR (`PlanNode`
        Resolve/Search/Fact/Graph/Compose, `QueryPlan`), the offline rules planner (`plan` —
        fact-attribute questions route ahead of the RFC 0121 intent class; `PlannerTier`/`plan_with`
        stub seam for the future LLM tier), the executor (`execute` → typed `EvidenceSet` of atomic
        source-traceable `EvidenceItem`s, item cap 60, `RSN001`–`RSN005` diagnostics), and
        `AiRuntime::{plan, gather_evidence, reason}`. `ask`/`ask_stream`/MCP/EKL unchanged — cutover
        is 0124. Whole RFC 0118 series (0119–0123) fast-forwarded onto `main` this session
        (`30b37cb..c79b189`).
    - [~] **RFC 0127 — Web Console** (`ekos/docs/rfcs/0127-web-console.md`, umbrella, Accepted
      2026-09-02). A browser surface over a compiled workspace: the cross-system impact trace
      (the product's differentiating claim) has no visual form today. Per-increment impl RFCs
      just-in-time (0128+). **Phase 0 contracts landed, `devlog_150`:**
      - [x] **R1** — `ekos graph export`: the first bulk graph-extraction path in EKOS (every
        other read is per-object or `LIMIT 50`). `ekos_runtime::export_graph` — one pure
        read-only fn over `all_objects` + `all_relationships`, kind/rel-kind/min-degree filters,
        `--level aggregate` super-nodes (by kind or path prefix), degree-descending truncation
        reported in the payload. `--format json|ndjson`, deterministic modulo `generated_at`.
      - [x] **R2** — `ekos status --json` / `ekos ledger status --json`: one flat JSON object
        (entries/objects/relationships/evidence, backend tag, storage breakdown, mtime-proxy
        `last_write`). Text output unchanged (RFC 0116 parity kept). Added
        `KnowledgeStore::evidence_count` (real on sqlite/fact/partitioned; `Err` on the
        distributed gateway pending a fan-out RPC) + `Ledger::format_tag`.
      - [x] **R3** — `ekos_graph_export` MCP tool: thin wrapper over R1's fn so the console reads
        the graph over one transport (MCP TCP). Classified `Expensive` → opportunistically cached.
      - [x] **RFC 0128 — Phase 0 (part 2), `devlog_151`** (`ekos/docs/rfcs/0128-web-console-phase-0.md`,
        Accepted 2026-09-03): **R4** — `ekos mcp serve --tcp --tcp-token-file` (or `EKOS_MCP_TOKEN`):
        first line must be an `initialize` carrying `params._meta.token`, hand-rolled constant-time
        compare, `-32001 unauthorized` + close otherwise; token-less `--tcp` unchanged (RFC 0115
        back-compat); stdio never gated. **Python MCP client** — `web/api/app/mcp_client.py`,
        ~150 lines asyncio, raw NDJSON/TCP, no MCP SDK; `EkosMcpClient` + lazy per-workspace
        `ClientPool`; unwraps `{content:[{text}]}` tool results, one reconnect retry. **`web/`
        skeleton** — FastAPI app factory (`create_app`), pydantic-settings, `/api/health` +
        `/api/workspaces` + `/{id}/stats|graph|search` proxied to the MCP tools, static-token
        console auth via `secrets.compare_digest`; `runner.py`/`scheduler.py`/`commands.py`/
        `config_io.py` are Phase 1–4 stubs. Vite + React 18 + TS shell (one page). `docker-compose.yml`
        (api + ui; `ekos` binary + workspace bind-mounted; console spawns the MCP servers itself in
        Phase 1). New `web` CI job: build `ekos` release, ruff + pytest (`EKOS_BIN`-gated live test)
        for `web/api`, tsc + vite build for `web/ui`. E2E verified against this repo's own `.ekos/`.
      - [x] **RFC 0129 — Phase 1: shell + statistics, `devlog_152`** (`ekos/docs/rfcs/0129-web-console-phase-1.md`,
        Accepted 2026-09-03). Auth stays a single static `CONSOLE_TOKEN` (role split → Phase 3);
        `McpSupervisor` is its own module, separate from the Phase 3 job runner.
        - [x] **R5** `ekos doctor --json` — `{schema_version, ok, checks:[{name,status,detail}]}`,
          always exits 0. Text output byte-identical.
        - [x] **R6** `ekos ledger timeline [--json] [--bucket day|week|month] [--since]` —
          cumulative object/relationship counts bucketed by `KirObject::created_at`. Backend-
          agnostic (one `all_objects`+`all_relationships` pass), **no new `KnowledgeStore` method**,
          no per-backend branch. `--since` trims display only.
        - [x] **Logging fix** — `emits_machine_output()` routes `status --json` / `doctor --json` /
          `ekl --json` / `ledger status|timeline --json` / `graph export` logs to stderr (a latent
          R2 bug: tantivy log lines were interleaving with the JSON on stdout).
        - [x] **Console** — SQLite `Workspace` registry (SQLModel, 1 table; `WORKSPACES_JSON` is
          now just a seed); `McpSupervisor` (per-workspace `ekos mcp serve --tcp`, random R4 token,
          readiness probe, exp-backoff restart, graceful teardown); `readproc.py` read-only
          subprocess seam (3-shape allowlist, `cwd=<ws>`, never a shell — NOT the Phase 3 runner);
          `routes/stats.py` — `/stats` `/health` `/stats/{timeline,kinds,queries}`.
        - [x] **UI** — react-router + recharts dashboard (stat tiles, growth area chart, kinds bar,
          storage bar, query-log stats, doctor checklist); workspace register form + server-status
          chips. `types.ts` still a hand-stub (gen wired, not CI-gated).
      - [x] **RFC 0130 — Phase 2: `ekos.toml` config UX, `devlog_153`** (`ekos/docs/rfcs/0130-web-console-phase-2.md`,
        Accepted 2026-09-03). Auth stays the static `CONSOLE_TOKEN` (RFC 0129 §10 Q3 resolved —
        role split does NOT move up; it's Phase 3). Raw editor + validate + preview-scan;
        structured `[observe]` view is read-only. **Found on first run: this repo's `ekos.toml`
        has `*.lock` in ignore-patterns — a no-op, since patterns match dir names not globs.**
        - **R7** `ekos config validate --json` — `{ok, errors, warnings}`; errors from
          `deny_unknown_fields`/TOML syntax, warnings = observe-focused (ignore-pattern-looks-like-
          a-path — matched by dir NAME not glob; observe-path-missing; observe-empty).
        - **R8** `ekos config preview-scan --json` — walks what `build` would observe (same
          `walkdir`+`filter_entry`), counts files + `by_extension` + `ignored_dir_hits`
          (`dirs_skipped: 0` = the pattern matched nothing). Reuses `source_fingerprint`'s walk.
        - **Console**: `config_io.py` (tomlkit read/validate/`.bak` write/observe-diff);
          `routes/config.py` — `GET`/`PUT`/`POST validate`/`POST preview-scan`. `PUT` that narrows
          `paths`/`ignore-patterns` returns an `append_only_warning` (devlog 43 — future builds
          only, wipe+rebuild is the only remedy, a Phase 3 job).
        - **UI**: `/w/:id/config` — textarea editor + Validate + Preview-scan + Save (disabled
          until validate passes) + read-only observe summary.
      - [x] **RFC 0131 — Phase 3: command runner + job runner + OIDC auth, `devlog_154`**
        (`ekos/docs/rfcs/0131-web-console-phase-3.md`, Accepted 2026-09-03). First browser
        mutation → brings the read/write role split. Auth is **OIDC** (Authorization Code + PKCE,
        `authlib`, signed session cookie, a claim → write role) with a **two-static-token
        fallback** when `OIDC_ISSUER` is unset (`CONSOLE_TOKEN` = read, `CONSOLE_WRITE_TOKEN` =
        write). Run logs render in a plain `<pre>` (ANSI stripped server-side), not xterm.js.
        Console-only, no Rust changes.
        - **auth.py** — `Principal{subject,email,role}`, `/api/auth/{login,callback,logout,me}`,
          `require_role("read"|"write")` (401 unauth, 403 wrong role) replaces `require_console_token`.
        - **commands.py** — the real `COMMAND_ALLOWLIST` (doctor/build/recover/resolve/compile/
          commit/pipeline/clean/status/graph export/ledger repair|migrate/artifact repack/docs
          generate/ekl). `is_write` per command; hardcoded argv; never a shell; path params
          resolved against workspace roots.
        - **runner.py** — `JobRunner`: one worker + `asyncio.Lock` per workspace (RFC 0104 — two
          writes on one ws is a guaranteed conflict), bounded queue (429 when full), stream
          stdout+stderr to `.ekos-web/runs/<id>.log`, SIGTERM→SIGKILL cancel, chained `pipeline`
          with per-stage status, startup sweep of stale `running` rows → `interrupted`.
        - **models.Run** table; **routes/{auth,commands,runs}.py**; SSE `/api/runs/{id}/logs`.
        - **UI** — auth gate (Sign in / write-token field), `/w/:id/run` command cards,
          `/runs/:id` streaming log + cancel, `/w/:id/runs` history.
      - [x] **RFC 0132 — Phase 4: scheduled runs, `devlog_155`** (`ekos/docs/rfcs/0132-web-console-phase-4.md`,
        Accepted 2026-09-03). SQLite `Schedule` row = source of truth (APScheduler `AsyncIOScheduler`
        rebuilt from the table on start — no pickle job store). Every schedule has a **required
        `notify_url`** POSTed `{schedule_id, run_id, status, …}` on a non-succeeded run, plus a UI
        last-run chip. `build_trigger` — cron (`CronTrigger.from_crontab`, UTC) or interval,
        validated at create → 422. `JobRunner.submit` gains an `on_done` terminal-status callback
        (the only Phase 3 change). `routes/schedules.py` — `GET` (read) / `POST` / `PATCH` /
        `DELETE` / `POST /{id}/run-now` (write). UI `/schedules` page (write-role only). 68/68
        pytest.
      - [x] **RFC 0133 — Phase 5: graph view (LOD 0/1), `devlog_156`** (`ekos/docs/rfcs/0133-web-console-phase-5.md`,
        Accepted 2026-09-03). 2D `react-force-graph-2d` (revises 0127 §9.2's 3D). LOD 0 aggregate
        super-nodes → click to expand one kind (LOD 1, 500-node budget); kind/rel-kind filter
        toggles (`CoupledWith`/`FeedsInto` off by default); `min_degree` slider; search-with-fly-to;
        object panel = `ekos_state` (properties, relationships, one evidence row per claim). API:
        `GET /workspaces/{id}/objects/{id}` (proxies `ekos_state`) + `include_properties` on
        `/graph`. `GraphCanvas` is a lazy chunk (177 KB) — entry bundle unchanged. 72/72 pytest.
      - [x] **RFC 0134 — Phase 6: graph time-travel (timelapse slider), `devlog_157`**
        (`ekos/docs/rfcs/0134-web-console-phase-6-graph-time-travel.md`, Accepted 2026-09-04). A
        ledger-time slider under the graph. Rust: `as_of` + `include_first_seen` on
        `ekos_runtime::export_graph` → `ekos graph export --as-of/--first-seen` + `ekos_graph_export`
        params (**closes the `--as-of` deferral**). API: `as_of` + `include_first_seen` on `/graph`,
        `as_of` on `/objects/{id}`; slider ticks reuse `/stats/timeline`. UI: `GraphTimeline`
        (day-bucket range + activity histogram + play), client-side `fs <= T` filter over the union
        fetch, **frozen layout** (`onEngineStop` pins `fx`/`fy`), "viewing as of" banner, panel
        `as_of`. Known limit: only as deep as the ledger's retained history — flat on a
        wiped-and-rebuilt workspace (RFC §7). 78/78 pytest.
      - [x] **RFC 0136 — Phase 6 remainder (graph v2), `devlog_164` (2026-09-05).** Neighbourhood
        isolation (`GET /workspaces/{id}/neighborhood/{object_id}`, proxying the existing,
        unmodified `ekos_neighborhood` MCP tool — a real sub-graph, both nodes *and* edges, not
        just an id list), impact mode (`GET /workspaces/{id}/impact/{object_id}`, proxying
        `ekos_impact`; renders as hop-distance node coloring + highlighting already-loaded edges
        between two impacted nodes, since `ekos_impact` returns hop-depth nodes not an edge path —
        see the RFC's own §3 for why precise edge-path attribution needs a new Rust primitive,
        deliberately not built here), server-side ForceAtlas2 layout (`POST
        /workspaces/{id}/graph/layout` — `networkx` + `fa2_modified`, the real Python equivalent
        of RFC 0127's "graphology + ForceAtlas2" line, which named a JS-only library; `lru_cache`
        keyed on graph structure), and PNG/glTF export (entirely client-side — canvas
        `toBlob`/a hand-built minimal valid glTF 2.0 document, no backend involvement). **A real
        scope finding, not assumed going in: zero Rust-side changes** — every piece is `web/api` +
        `web/ui` only. 20 new Python tests (8 pure-function layout unit tests, 8 route unit tests
        via the existing `RecordingMcp` fake, 4 live tests against this repo's own compiled
        `.ekos/`); `tsc -b --noEmit` + `vite build` clean (this project's only frontend gate).
        **Not visually verified in a real browser** — no browser tooling available this session;
        verified instead via full backend test coverage, strict typecheck, a clean production
        build, and confirming Vite's dev server serves every new module without a transform error.
      - [x] **Phase 7 (hardening), `devlog_165`, 2026-09-05 — done** (2 items below deliberately
        out of scope for a hardening pass, not left incomplete; see their own entries).
        - [x] **Distributed `evidence_count` RPC — fixed.** `WorkerRequest::EvidenceCount` +
          `QueryWorkerClient::evidence_count` (same shape as `ObjectCount`/`RelationshipCount`,
          RFC 0113's existing pattern) + `DistributedLedger::evidence_count`'s real fan-out
          replacing the `Err` stub. `ekos status --json`/`ekos_status` now report a real evidence
          count on a distributed workspace instead of `null`. Real end-to-end test (a live
          coordinator + 2 query workers, real `KirEvidence` fanned out and summed), not mocked.
        - [ ] **Deferred within R1** (`ekos graph export`): true streaming ndjson — `Runtime`
          currently builds the whole `GraphExport` in memory before any output writes begin (only
          the *write* side is incremental); genuinely streaming would need the graph-construction
          side restructured as a lazy iterator, a bigger `ekos-runtime` refactor. Not attempted as
          part of web-console hardening — the console's own `ekos_graph_export` calls are already
          capped (`max_nodes`/`max_edges`, default 5000/20000), so this specifically matters for
          the CLI's own uncapped standalone export, not the console.
        - [ ] **Deferred within 0134**: per-commit (sub-day) checkpoint ticks, source/world-time
          slider axis — both real, but source/world-time specifically was a *deliberate* RFC 0134
          design decision ("Ledger time, not source/world time... world time needs every
          observation to carry a trustworthy source timestamp, which most don't"), not a simple
          polish item — would need every analyzer to carry meaningful observation timestamps.
        - [x] **Deep-linking `?as_of=&focus=` — done.** `Graph.tsx` seeds `selectedId`/`focusId`/
          `asOf` from `useSearchParams()` on mount (lazy initializers, read once) and syncs them
          back one-directionally (state -> URL, `replace: true`) as the time-travel slider or
          object selection change; a bare `?focus=<id>` with no other params forces an expanded
          object-level view rather than landing on an overview the id can't resolve against. A
          "🔗 copy link" toolbar button shares `window.location.href`. Typecheck/build-verified
          only — no browser available this session to visually confirm.
        - [x] **Performance pass — done.** Every route now uses `react-router-dom`'s per-route
          `lazy` (v6.4+) instead of a top-level `import`; production build's main chunk drops
          669KB -> 254KB and `Dashboard`'s `recharts` dependency (376KB) is isolated to its own
          chunk. `GraphCanvas` was already component-level lazy; this extends the same idea to
          every page. Confirmed via a clean `vite build` with no chunk-size warning (there was one
          before).
        - [x] **Theming — checked, no work needed.** `index.css` already carries ~70
          `var(--...)` custom-property usages (color, spacing, radius) from earlier phases; no
          hardcoded-color/light-mode-only styling found to fix.
        - [x] **Docs/packaging — done.** `web/README.md` rewritten for current (Phases 0-6
          shipped) status, replacing stale Phase-0-skeleton language; root `README.md`'s Web
          console section header now credits RFC 0136; `web/docker-compose.yml` dropped the dead
          `mcp_host`/`mcp_port` seed fields and `host.docker.internal` extra_hosts entry (confirmed
          dead via `WorkspaceSeed`'s own docstring — the supervisor has owned spawning+porting
          since Phase 1) and added the session-secret/write-token env vars the current auth flow
          needs. No production Dockerfile added for `web/ui` — the compose file is dev-convenience
          only (runs Vite's dev server, not a built bundle), and nothing in RFC 0127 asked for a
          production deployment manifest.
  - [x] **RFC A — RFC 0096, `devlog_113`**: `AS OF <timestamp>` (new bulk
    `all_objects_at`/`all_relationships_at` on `KnowledgeStore`, both backends — the primitive didn't
    exist before, only single-id `object_at`/`relationships_at`, RFC 0047) and `COUNT`/`GROUP BY`
    (reuses the existing flat `Vec<Row>` `EklResult` shape, no new variant needed — a simplification
    found while implementing). `AS OF` + `FROM` explicitly rejected (`EklError::
    AsOfWithFromUnsupported`), not silently degraded — `load_neighborhood`/`trace_impact` have no
    time-aware equivalents yet. Object+Relationship `JOIN` deliberately deferred as its own future
    RFC — the one extension that actually breaks EKL's "six flat clause types" design ethos. 24 new
    tests, full workspace gate clean (103/103 test groups), `tests/integration` 3/3. Live-verified
    against this repo's own real 687-file self-analysis ledger: `COUNT GROUP BY kind` renders real
    per-kind counts, `AS OF '<now>'` matches current-state counts exactly, `AS OF` before this
    workspace's ledger existed correctly returns 0.
  - [x] **RFC B — attempted, found unsafe, deliberately not shipped (2026-08-26).** Built a
    `StoreCache` decorator (mtime-fingerprinted, reopen-on-change) exactly as scoped — full
    workspace gate passed, then a new regression test caught a real, serious problem before it
    shipped: `FactLedger::open` holds tantivy's `IndexWriter` lock for the **whole open handle's
    lifetime**, not just during a write (`SearchIndex` stores the writer as a field,
    `crates/ledger/src/search.rs`). Caching the open handle across MCP calls — the entire premise
    of RFC B — means the server would hold that exclusive lock indefinitely while idle between
    calls, **blocking any real `ekos build`/`commit` running in a separate process** from ever
    acquiring it for as long as the server stays up. Not a hypothetical: reproduced directly with a
    unit test simulating a concurrent external write, which failed with a real `LockBusy` error.
    The original "reopen every `tools/call`, drop immediately after" design was never actually the
    naive choice it looked like — it's the only design that keeps the lock's held duration short
    enough not to starve a concurrent writer. Fixing this properly needs a genuine read-only
    `FactLedger`/`SearchIndex` open path that skips acquiring the writer at all (routing the one
    write-capable MCP tool, `ekos_identity_review`, through a separate write-mode open) — real new
    storage-layer scope, not a caching-layer concern, and the same root cause already named as the
    top-priority item in `docs/GAP_ANALYSIS.md` §11 (Storage Architecture Phase 1: "`FactLedger`
    v3's actual single-writer enforcement is tantivy's own `IndexWriter` lock, an incidental side
    effect, not a designed mechanism"). Code reverted (`git stash`, message "RFC B (StoreCache) -
    abandoned, unsafe write-starvation design" — recoverable, not deleted, since the fingerprinting
    logic itself is real and reusable once a read-only open path exists to cache safely). No RFC
    filed — the design never reached a state worth documenting as accepted.
  - [x] **RFC B, done properly — RFC 0097, `devlog_114` (2026-08-26).** Went to the real root
    instead of patching around it: `SearchIndex::open_read_only` (never calls `Index::writer(..)`,
    so it never acquires tantivy's lock at all — only `IndexReader`, always safe to hold
    indefinitely), `FactLedger::open_read_only` (fails cleanly on a never-built workspace, refuses
    to self-heal corrupt runs read-only, skips the write-requiring search-index catchup — an
    honest, documented limitation: `find_objects` may lag a separate writer, every other read stays
    fully current), new `LedgerError::ReadOnly` write guard, `open_store_read_only`
    (`crates/cli/src/commands/store.rs`, bootstraps a genuinely fresh workspace via a short-lived
    writable open+drop so the existing "empty workspace just works" contract survives). `StoreCache`
    rebuilt on this — the abandoned attempt's fingerprinting logic was salvaged, not thrown away,
    just built on the right primitive this time. `ekos_identity_review` (the one write-capable MCP
    tool) extracted to bypass the cache entirely via its own fresh writable open. 7 new tests
    including the exact regression (a read-only handle staying open never blocks a concurrent
    writable open). Full workspace gate clean, `tests/integration` 3/3. **Live-verified against
    this repo's own real 5529-object ledger**: ran the real `ekos mcp serve` binary, two cached
    `tools/call`s returned identical results (handle reuse confirmed), then a genuine concurrent
    `ekos build` completed successfully while the server's cached handle stayed open — the exact
    scenario that failed with `LockBusy` under the first design.
  - [x] **RFC C — RFC 0098, `devlog_115` (2026-08-26).** Real SSE/NDJSON streaming for all three
    real providers (Anthropic/OpenAI/Ollama) via a new default-implemented `LlmProvider::
    complete_stream` (falls back to `complete` — zero breakage for `MockLlmProvider`/test-only
    implementors), a new dependency-free `stream_lines` primitive (`Response::chunk()`, not
    `bytes_stream()` — no new Cargo feature/dependency needed), `AiRuntime::ask_stream`, and `ekos
    ask --stream` (rejects `--stream --json` together). A real, non-obvious `async_trait` lifetime
    pitfall found live: a borrowed `&mut (dyn FnMut(&str) + Send)` callback fails to borrow-check
    inside `#[async_trait]`'s macro expansion (it collapses elided lifetimes to one shared name,
    breaking the implicit HRTB a borrowed-str callback needs) — fixed by taking an owned `String`
    per chunk instead. `CachedLlmProvider` deliberately bypasses its disk cache for streaming calls.
    The trailing `{"cited_evidence": [...]}` block is honestly NOT hidden during live streaming (a
    named, accepted v1 limitation — a buffering scheme to hide it was investigated and rejected as
    a real correctness risk for a cosmetic gain). MCP streaming explicitly out of scope (no
    progress-notification mechanism in its stdio protocol today; `ekos_ask` isn't even an MCP tool
    yet). 20 new tests (13 offline provider-parsing tests via extracted `StreamAccumulator`/
    `apply_stream_line` pure functions, 1 `ask_stream` test, 1 CLI rejection test, plus provider
    unit tests), full workspace gate clean, `tests/integration` 3/3. Live-verified against a real
    local Ollama daemon twice — a standalone probe (9 real incremental chunks, correct final
    content/token usage) and the full real CLI path (`ekos ask --stream` against a real, freshly
    built EKOS workspace, correct streamed prose + Sources section). Also confirmed the observed
    slowness against this repo's own large (~5,500-object) ledger is pre-existing (reproduced
    identically on the unmodified non-streaming `ask` path), not a regression from this RFC.
  - [x] **RFC D — RFC 0099, `devlog_116` (2026-08-26).** Real conversation memory: `LlmRequest`
    gains `history: &[Message]` (15 call sites across 11 files mechanically updated to
    `history: &[]`, zero behavior change for every pre-existing single-shot caller — a search-
    and-replace near-miss corrupted two unrelated structs that happen to also have a `max_tokens`
    field, `AiRuntimeConfig::default()` and `openai.rs`'s own wire-type definition, caught by
    reading the real `cargo build` output, not the script's own success count); all three real
    providers now build `messages` as `[system] + history + [current turn]` (Anthropic: history +
    current, system stays its own top-level field); `AiRuntime::ask_with_history`/
    `ask_stream_with_history` (`ask`/`ask_stream` now thin empty-history wrappers);
    `ekos ask --session <name>` persisting `.ekos/ask-sessions/<name>.json` (strict
    `[A-Za-z0-9_-]+` name validation — rejects anything that could escape the directory, rather than
    silently sanitizing). `ConversationTurn` deliberately stores the *clean* question/answer, never
    the raw grounded prompt or raw citation-block response, so history doesn't re-inflate every
    later turn with repeated retrieved-context JSON. Retrieval stays turn-local (no cross-turn
    blending) and there's no token-budget cap on accumulated history yet — both named, deliberate
    v1 limitations, not oversights. 18 new tests (provider wire-format placement, cache-key
    extension, real history-threading via a request-recording mock provider — not just "it
    compiles" — session name validation/round-trip), full workspace gate clean, `tests/integration`
    3/3. **Live-verified against a real local Ollama daemon with a real two-turn session**: turn 2
    asked a question with no possible answer from ledger retrieval at all ("what was my previous
    question about?") and the model answered correctly, proof the real conversation history was
    used, not just plumbed through unused code; the session file round-tripped on disk as two clean
    question/answer pairs with no leaked retrieval context or citation JSON.
  - [x] **RFC E — RFC 0138, `devlog_166` (2026-09-05).** End-to-end agent/answer evaluation
    harness — distinct from RFC 0126's narrower, CI-gated, LLM-free retrieval-only harness. New
    `ekos-evals` crate (`runners::{agent_runner, retrieval_runner}` +
    `evaluators::{answer, evidence, retrieval, completeness, groundedness, trajectory}` + `report`
    aggregation), new `ekos eval run --dataset <name> [--agent claude|ollama|openai] [--category]
    [--limit] [--json] [--output]` CLI subcommand, and `evals/` at the repo root (`datasets/*.yaml`
    — architecture/code/lineage/security/adversarial, 32 real scenarios verified against this
    repo's own ledger before being written down; `reports/` for generated JSON). `AiAnswer` gains
    `token_usage: TokenUsage` (lifted from the existing `LlmResponse`, previously discarded).
    Retrieval evaluator reuses `ekos_runtime::retrieval_eval::recall_at_k` (RFC 0126) rather than
    reimplementing rank-metric math. Every score is `Option<f32>`/`Option<f64>` — `None` means not
    applicable, excluded from that metric's average, never silently scored as a pass. Deliberately
    **not wired into CI** (real LLM calls against a real workspace; see the RFC's Non-goals) and
    **not an LLM-judge** (every score is deterministic keyword/id matching, consistent with the
    project's existing no-fabrication ethos). 26 new unit tests in `ekos-evals` (pure evaluator/
    schema/report logic, no LLM), full workspace gate clean (`build`/`test`/`clippy -D warnings`/
    `fmt --check`), `tests/integration` 5/5 unaffected. **Live-verified against this repo's own
    real ~5,533-object self-analysis ledger with the real local `llama3:latest` Ollama provider
    already configured in `ekos.toml`**: a real 32-scenario run (`Answer correctness 45.8%`,
    `Evidence groundedness 77.8%`, `Recall@10 75.0%`, `Hallucination rate 12.5%`, `Status: FAIL`)
    — inspecting the saved JSON report confirmed the harness correctly caught 4 real
    hallucinated-answer scenarios in the adversarial set (the small local model fabricating detail
    about a nonexistent entity instead of declining) and correctly passed the other 3, a genuine
    finding the harness exists to surface, not a bug in it.
  - [x] **SonarCloud scan regression — found and fixed, `devlog_167` (2026-09-05, commit
    `7942fe2`).** The prior session's `sonar.tests` fix (`3756a9b`) left `sonar.sources` unset;
    confirmed via `-X` that the scanner does NOT default it to `.` once `sonar.tests` is set,
    dropping indexing to the 24 files matching `sonar.test.inclusions` and nothing else (0 of 237
    `.rs`, 0 of 26 non-test `web/api/app/*.py`, 0 of 22 non-test `web/ui/src/**/*.tsx`) — the scan
    still "succeeded" and reported a clean Quality Gate, because ~0 analyzed source has ~0 issues.
    Fixed with `sonar.sources=.`: indexing 24 → 2,941 files, `ncloc` 81k/`files` 294/`coverage`
    86%+ appeared for the first time (previously absent from the API, not zero — never computed).
    Real analysis then surfaced a genuine `new_coverage` gate failure (73.0% vs. 80%), 205 of 251
    uncovered new-code lines traced to RFC 0138's own `ekos-evals` crate never getting the
    `agent_runner`/`MockLlmProvider` test its own RFC promised — written for real this session,
    `new_coverage` → 84.4%, Quality Gate OK. Verified on a fully-committed, clean-blame rescan:
    `alert_status: OK`, reliability/security/maintainability all A, 0 bugs/vulnerabilities/hotspots.
  - [x] **RFC 0138 Phase 2 — 7-category eval suite + cache/resource metrics + run history,
    `devlog_168` (2026-09-05).** Grew the harness from 5 categories/32 scenarios to 7/101:
    Architecture (20)/Code (15)/**Dependencies (12, new)**/Lineage (12, refocused)/**History (12,
    new)**/Security (12)/Adversarial (18) — every fact verified against the live ledger, every
    dependency-style phrasing verified via `ekos ask --explain` to actually route to
    `QueryType::Structural` before being written down. Category G (adversarial) now treats
    "Insufficient evidence" as the canonical expected refusal phrase. New metrics beyond the five
    headline scores: real cache-hit token attribution (`LlmProvider::cache_stats()` new default
    trait method + `CachedLlmProvider` atomic hit/miss counters + `AiRuntime::cache_stats()`
    passthrough — a miss-count delta means *that* call genuinely spent tokens, not an estimate),
    CPU time + peak RSS (`ekos_evals::resource`, `/proc`-based, Linux-only, honestly `None`
    elsewhere), and a new `ekos eval history` command reading every saved report back as a trend
    table. Real forward-compat bug found by actually running the new command (not just its unit
    tests): the new report fields had no `#[serde(default)]`, so a report saved minutes earlier
    failed to parse — fixed, with a regression test pinning a pre-fix JSON shape. Two real
    operational findings along the way: an interrupted `ekos build` needed `ekos ledger repair`'s
    own designed-for-this tantivy segment-merge path (3 min, 3/3 segments verified clean — RFC
    0104/0097's self-healing working under a genuine failure, not a simulated one), and the
    compiled self-analysis ledger was found to lag git history significantly (RFCs only to 0095,
    devlogs only to 111 were actually compiled in) — every Category E scenario is grounded only in
    content confirmed present via direct ledger query, not assumed from git. 33/33 `ekos-evals`
    tests (including a real test loading the actual checked-in `evals/datasets/` directory, not a
    tempdir), full workspace gate clean, `tests/integration` 5/5. Live-verified: a real 3-scenario
    run against the now much larger (28,024-object) refreshed ledger produced a report with every
    new metric line populated, and `ekos eval history` correctly read back all three of this
    session's saved reports as one trend table.
  - [x] **RFC 0138 in the Web Console + SonarCloud badges, `devlog_169` (2026-09-05).** New
    read-only `GET /workspaces/{id}/evals/reports[/{filename}]` route (`web/api/app/routes/
    evals.py`, path-traversal containment mirrors `config_io.config_path`'s exact
    resolve()+parent-check pattern) reading the same `evals/reports/*.json` files the CLI already
    writes; a new `eval-run` entry in the existing command allowlist (`is_write=True`, 3600s
    timeout) means the console's existing generic `Run` page auto-generates a trigger form for it
    — no bespoke run-trigger UI needed. Two new UI pages (`Evals` history table, `EvalDetail`
    11-tile metrics grid + per-scenario breakdown) wired into the per-workspace tab bar. 10 new
    backend tests (empty state, summary shape, corrupt-file-skip, detail fetch, 404, 3 path-
    traversal attempts, role gating, `eval-run` registration), 6 new frontend tests, `ruff`/
    `tsc -b`/`vite build` all clean. **Live-verified**: built a fresh release `ekos` binary (the
    one on disk predated the `eval` subcommand by two weeks — a real, easy-to-miss staleness trap,
    caught before it silently broke the trigger command), ran the real FastAPI backend + Vite dev
    server locally, registered this repo as a workspace, and fetched real report data through
    `localhost:5173/api/...` — the exact path a browser hits. No Chrome browser tool was available
    in this environment for an actual screenshot/click-through — named as a real, not glossed-over,
    gap versus the ideal verification standard. Also added SonarCloud Maintainability/Reliability/
    Security/Quality-Gate badges to the top of the root `README.md`.
  - [x] **Real finding from `ekos eval run`, not a harness bug: current agent answer quality is
    weak — needs improvement, not just measurement.** The most complete run so far
    (`evals/reports/20260905T144932Z-ekos-full.json`, the pre-Phase-2 32-scenario suite against
    `ollama llama3:latest`, the model this workspace's `ekos.toml` is configured with) came back
    `Status: FAIL` against every gate: Answer correctness 45.8% (gate ≥85%), Evidence groundedness
    77.8% (gate ≥90%), Completeness 43.1% (gate ≥80%), Hallucination rate 12.5% (gate ≤5%). A
    smaller architecture-only rerun after RFC 0138 Phase 2 scored even lower (Answer correctness
    11.1%, 0/3 passed) — small-sample noise, but consistent with the same weakness, not a
    contradiction. This is the harness doing exactly its job (RFC 0138's whole point), not
    something to silence — the underlying gap is real. **Not yet done**: a full run of the current
    101-scenario, 7-category `ekos-full` dataset (only the older 32-scenario version has ever been
    run end-to-end) to get an honest current baseline; then close the gap itself — candidates,
    roughly in order of expected leverage: (1) A/B a stronger provider via `ekos eval run --agent
    claude` (needs `ANTHROPIC_API_KEY`, currently unset in this environment) or `--agent openai`
    against the same suite, to separate "local-model-specific weakness" from "prompt/retrieval
    weakness that would hurt any provider"; (2) inspect low-scoring scenarios' actual answers in
    the saved report JSON (`scenarios[].answer_score`/`error`) for a real failure-mode pattern
    (wrong-but-plausible answers vs. right-fact-wrong-phrasing the keyword matcher is just too
    strict for) rather than guessing; (3) only after that diagnosis, consider prompt tuning in
    `ai.rs`'s `REASON_SYSTEM_PROMPT`/`DEFAULT_SYSTEM_PROMPT` or retrieval-side changes (`AiRuntime
    Config`'s `max_matches`/`neighborhood_depth`/`max_context_chars`) — not a blind swap, since
    RFC 0138's evaluators are deliberately strict keyword/id matching (RFC 0138 Non-goals: no LLM
    judge), so part of any low score may legitimately be matcher strictness rather than a bad
    answer; distinguishing the two is step (2)'s job before touching anything in step (3).

    **Resolved 2026-09-06 (devlog_170)**: ran the full 101-scenario `ekos-full` baseline
    (`evals/reports/20260906T132949Z-ekos-full-baseline.json`, 47/101 passed). Diagnosis (step 2)
    found a real, separate bug first: `ekos.toml`'s `[observe] ignore-patterns` was missing
    `evals/` and a 2.3GB local `test-runs/` directory (RFC 0111/0113 E2E leftovers), so the ledger
    was self-contaminated — `ekos ask` on `sec-001` cited `evals/datasets/security.yaml` back at
    itself instead of naming `redaction.rs`. Fixed both, rebuilt the pipeline from scratch, and
    re-ran clean (`evals/reports/20260906T182532Z-ekos-full-clean.json`, 48/101 passed). Result:
    hallucination rate improved (12.9%→9.9%) and evidence groundedness improved (75.5%→78.3%), but
    answer correctness (39.3%→37.6%) and completeness (37.6%→36.8%) stayed flat, and recall@10
    dropped (75.0%→65.0%, not yet root-caused — retrieval-ranking shift from a smaller corpus, or
    `ollama` sampling noise). **Conclusion**: contamination was a real, worth-fixing bug but not
    the dominant cause of the weak scores — `llama3:latest`'s own answer-generation quality is.
  - [ ] **RFC 0139 — answer quality (`ekos/docs/rfcs/0139-answer-quality.md`, accepted 2026-09-06).**
    Investigating the 48/101 baseline found defects in three independent layers, not one. Two
    findings reshaped the work: (a) "retrieval starves the model" is **false** by evidence volume —
    median input tokens are 670 for zero-scoring scenarios vs 428 for perfect ones, and 11 of 22
    *correct* answers came from <300 tokens; (b) two of the five headline metrics are measured over
    a minority of the suite — **69 of 101 scenarios cited nothing**, so groundedness 78.3% is a mean
    over 46 scenarios (`(11 refusals + 25 cited)/46 = 0.7826` exactly), and `hallucination_rate`
    divides by 101 for a phenomenon defined only on the 21 `should_refuse` scenarios (the honest
    number is **10/21 = 47.6%**). One genuinely good result was buried: **zero invalid citation ids
    in the whole run**.
    - [x] **Phase 0 — failure attribution (done).** `ekos eval run --save-answers` now persists the
      answer, the evidence the model was *shown* (via the offline `gather_evidence`, no LLM call),
      the cited/retrieved ids, and the pipeline diagnostics (`AI001`/`RSN001`…) that were previously
      dropped. Each scenario is attributed deterministically to `retrieval` (the fact never reached
      the model) vs `generation` (it was shown and the answer omitted it) — the question the RFC 0138
      baseline could not answer. Report also now prints `fabrication_rate`, `invalid_citation_rate`
      and the "answered but uncited" count, and carries a `ruler_version` so a grading change can
      never be confused with a system change. First signal from a 6-scenario smoke run: **4 of 4
      failures attributed to retrieval, 0 to generation** — the opposite of what the token-volume
      proxy suggested, which is exactly why this phase came first. Full-suite R0
      (`evals/reports/20260906T215630Z-ekos-full-R0.json`) reproduces the published baseline exactly
      (48/101, 37.6/78.3/36.8/65.0/9.9) — transcript capture changed no grading — and attributes
      **36 of 38 gradeable failures to retrieval, 2 to generation**.
    - [x] **Root cause found by Phase 0 — neighbourhood flooding (RFC 0139 §3.0).** **26 completely
      different questions received byte-identical evidence** (`ekos-semantic — related to ekos`,
      `walkdir — related to ekos`, …): all classified `QueryType::Lexical`, all resolved the token
      **"ekos"** — which appears in nearly every question — to the `ekos` object, after which
      `Compose[Search(20), Graph{Neighborhood, hops:1}]` (`reason.rs:151-160`) flooded the evidence
      set with that object's neighbours, and the prefix-truncating 60-item cap (`reason.rs:307`)
      crowded out whatever `Search` had actually found. **35 of 89 scenarios (39%) got evidence
      that is >80% generic `related to ekos` noise; they score 32.1% answer correctness vs 41.9%
      for the rest**, and 9 are adversarial (4 fabricated — being handed a list of real EKOS crates
      as "evidence" for *"what port does the message broker listen on"* is exactly what converts a
      refusal into a fabrication). This also resolves the Motivation paradox: evidence *volume*
      never separated right from wrong answers because 26 scenarios got the same ~1,500 chars of the
      same irrelevant context. **No prompt change can fix this** — the answer isn't in the context.
    - [x] **§3.1 — search relaxation (done, `691bd8f`).** Every query term was `Occur::Must`, so a
      natural-language question required every content word in one document — search returned
      *nothing* for 80 of 89 scenarios, and the `ekos` neighbourhood was simply what remained.
      **tantivy 0.22 has no `minimum_number_should_match`** (verified against vendored source), so
      the design is append-only backfill: strict hits keep their exact ranks, relaxed hits append
      below, making recall/MRR/nDCG over the BM25 list provably non-decreasing. RFC 0126 gate
      **improved** (recall@10 0.84 → 0.98) with no re-baselining. Suite: answer correctness
      **37.6% → 48.1%**, zero-search scenarios 80/89 → 25/90, identical-evidence cluster 26 → 4.
    - [x] **§4.2 — robust citation parsing (done, `57a291e`).** `extract_citations` split on the
      last `{` in the response, so block-then-prose, pretty-printed, and fenced blocks all fell to
      `AI001` — which returns empty refs, which makes groundedness `None`, silently removing the
      scenario from the metric. Now scans balanced spans last-first and strips the block from the
      visible answer. `AI001` **16 → 6**.
    - [x] **§3.6 — fabrication regression: CLOSED by `43f352c` (devlog_172, entry below); history of the first two failed fixes (`0c63dc9`, `3e74863`).** §3.1
      pushed fabrications **10 → 15** exactly as this RFC's warning box predicted: relaxation makes
      evidence sets non-empty for questions about things that don't exist. *Attempt 1* (mark relaxed
      search hits weak, refuse when all-weak) never fired — graph-neighbourhood claims kept the set
      from being all-weak. *Attempt 2* (also mark planner-added neighbourhoods weak) hit 18/18
      adversarial with 0 fabrications **but collapsed `code` answer correctness 72.7% → 18.2%**,
      refusing 8 legitimate questions; reverted. **Root design flaw**: relaxation means honest
      questions also retrieve partial-overlap hits, so "all weak" cannot separate "nothing answers
      this" from "the match was loose but correct". **Next step — term-coverage scoring**: record
      *how many* query terms each hit matched (not just relaxed-vs-strict) and refuse only below a
      coverage floor. `supporting`/`weak` currently ship for rendering only.
    - [x] **Phase 1 — fair ruler (done: rulers v2 + v3, `9c7252f`/`3dd2ba4`/`2abb959`).**
      `ekos eval regrade` re-scores saved answers offline (no LLM calls) so a grading change can
      never be mistaken for a system change; verified to reproduce R0 exactly. v2 added token
      matching with separator/word-ending normalisation + `any_of` alternates; v3 stopped
      `completeness` voting twice in the composite (one missed keyword cost 2 of 3 slots), made an
      answered-but-uncited scenario score 0 for groundedness instead of vanishing from the
      denominator, and made a non-gradable scenario fail visibly instead of scoring a silent 1.0.
      **Measured on identical R0 answers: v1 48/101 (37.6%/78.3%) → v2 48/101 (37.1%/78.3%) → v3
      31/101 (37.1%/39.6%).** The published 48/101 was inflated; the honest baseline is 31/101.
      v2 *lowered* correctness because it removed 3 false positives the substring matcher had been
      awarding (`"runtime"` inside "AiRuntime", `"kir"` inside "KirObject", `"compile"` inside
      "ekos-compiler-core") — the old ruler was too loose as well as too strict.
      **Still open from Phase 1**: degenerate keys (`adv-014`'s `refusal_phrases` includes bare
      `"not"`; near-free-pass `expected_facts` like `"ledger"`/`"ekos"`), and raising metric power
      (only 10 of 101 scenarios carry `expected_objects`, so recall@10 is a 10-sample mean).
    - [x] **Phase 1 remainder — dataset hygiene (done, ruler v4, `e0ad385`).** Three checks could not
      fail: `adv-014` accepted a bare `"not"` as proof of refusal, `adv-010` the same with
      `"never"`, and `arch-010`/`lin-001`/`code-013` keyed on words appearing in 55-59% of ALL
      answers regardless of correctness (the REASON prompt itself says "structured evidence
      claims", so answers echo "evidence"). Two guards added so the class cannot return: a refusal
      phrase must not be short/generic, and **must not appear in the scenario's own question** —
      the second found the hard way, when my first fix added `"new version"` to `adv-014` whose
      question says "rather than appending a new version", letting a textbook fabrication score as
      a correct refusal. Also §2.6: an unresolvable `expected_objects` name now scores 0 instead of
      shrinking the relevant set (all 12 existing entries verified against the live ledger).
      Measured on identical R0 answers: v3 31/101 → v4 31/101, correctness 37.1% → 36.2%,
      recall@10 65.0% → 59.1%.
    - [x] **Fabrication regression CLOSED (`43f352c`, devlog_172).** Six attempts; five failed the
      same way (fixing fabrication by refusing, which never stayed confined to questions that
      deserved it — three of them reached a perfect adversarial score while collapsing `code`
      answer correctness to 18.2%). The sixth worked by doing the opposite: stop making the system
      refuse on the model's behalf and tell the model the rubric. The prompt said "say so
      explicitly" while the grader looked for 22 specific phrases. Final, ruler v4, 101 scenarios:
      **passed 31 → 39, answer 36.2% → 42.5%, groundedness 39.6% → 44.0%, fabrication 10 → 3** —
      better than the original system on every axis.
    - [x] **Superseded note (closed by `43f352c`) — §3.7 term-coverage scoring landed as infrastructure only
      (`ebd26b2`).** Third failed attempt on the same mechanism: attempt 1 (relaxed
      search hits weak) never fired; attempts 2 and 3 (neighbourhood weak; coverage-graded
      neighbourhood weak) both reached adversarial 18/18 with 0 fabrications while collapsing
      `code` answer correctness 72.7% → 18.2%. Both reverted. **The threshold was never the
      problem** — long questions legitimately produce sub-threshold coverage, so `is_all_weak`
      cannot separate "nothing answers this" from "loose but right" while a spurious neighbourhood
      is attached. **Next attempt must change §3.0's entity gate instead**: stop a corpus-wide hub
      name ("ekos", in nearly every question) from driving neighbourhood expansion. Fabrication
      stands at 15/101 vs a 10/101 baseline.
    - [ ] **Phase 1 remainder — metric power**: `any_of` alternates +
      normalisation (hyphen/underscore/space) + `en_stem` stemming so "redacted" matches
      `"redaction"` and "CKM" matches `"Canonical Knowledge Model"`; stop `completeness`
      double-counting a missed fact (it costs 2 of 3 composite slots today, so one substring miss
      fails a scenario at 0.33 against a 0.7 bar); score an answered-but-uncited scenario 0 for
      groundedness instead of dropping it from the denominator (**this moves published groundedness
      78.3% → ~35.6% on identical answers — a correction, not a regression**); remove degenerate
      keys (`adv-014`'s `refusal_phrases` includes bare `"not"`); broaden `expected_objects` beyond
      the current 10 so recall@10 stops being a 10-sample metric. Publish v1/v2 columns on the same
      saved answers via `ekos eval regrade` — no new LLM calls.
    - [x] **Phase 2 — retrieval, DONE 2026-09-14 (reconciled — most of it had already shipped
      under RFC 0139 §3.1/§3.2, this bullet just never got checked off).** `search.rs`'s every
      query term being `Occur::Must` was fixed by §3.1's progressive relaxation with
      **append-only backfill** (`691bd8f`) — strict hits keep their exact ranks and relaxed hits
      are appended below, so recall/MRR/nDCG over the BM25 list is provably non-decreasing versus
      strict-only, protecting RFC 0126's CI gate with no re-baselining needed. §3.2's CamelCase
      subword expansion (`6637592`) fixed `code-006` (`sql_analyzer` → `sql`+`analyzer` vs the
      indexed `sqlanalyzerpass`). Two items were still genuinely open and fixed this session:
      - [x] **The broken `terms.join(" OR ")` ladder.** `ai.rs::search_for_question`'s AND→OR→raw
        fallback joins terms with a literal `" OR "` — real boolean syntax on the SQLite FTS5
        backend this comment was written for, but the same string also reaches the tantivy
        backend through the same `retrieve` seam, whose tokenizer had no such keyword: "widget OR
        gadget" became three literal terms `widget`/`or`/`gadget`, all `Occur::Must` on the strict
        pass. A document matching both real terms but never containing the literal word "or"
        failed the strict pass on that phantom third term and surfaced only as a weak,
        partial-overlap relaxed hit instead of a full, confident match. Fixed by teaching
        `search.rs`'s tokenizer to drop bareword `and`/`or` as connector noise, never content —
        the same two words are already treated as English stopwords everywhere else in this
        codebase (`ai.rs::QUESTION_STOPWORDS`), so this brings both backends into agreement on
        what the same query string means rather than patching just the one caller that tripped
        over it. Regression-tested (confirmed to fail without the fix before being verified fixed).
      - [x] **Grading recall on the raw question instead of the query the pipeline actually
        issues.** `ekos-evals`' `agent_runner.rs` captured `retrieved_ids` by searching
        `RetrievalRequest::lexical(&scenario.question)` — the bare, punctuated, stopword-laden
        sentence — while `reason::plan()` (what the `ai.reason()` call two lines above it just
        ran) searches with `search_query(&understand(question, ..))`, a keyword-only string with
        stopwords and punctuation already stripped. The two queries can rank differently, so a
        saved transcript's recall@10 didn't always reflect what the model was actually shown.
        Fixed by exposing `reason::search_query` from `ekos_runtime` and having `agent_runner`
        call `understand` + `search_query` itself before capturing the ranked list, falling back
        to the raw question only if `understand` errors. `retrieval_runner.rs` (pure `mode:
        retrieval` scenarios) is unaffected — its own scenarios are already written as bare
        keyword strings (`"sql_analyzer pass"`, `"redaction"`), not natural-language sentences, so
        there is no pipeline-vs-grading query mismatch to fix there.
    - [x] **Phase 3 — generation, DONE (already shipped under RFC 0139 §4.1/§4.2/§4.3, this
      bullet also just never got checked off).** `extract_citations` splitting on the **last `{`**
      was replaced by `balanced_json_spans` — a real brace-depth-aware scanner, string-literal-safe
      (`57a291e`/`43f352c`) — closing the single highest-yield fix named here (24 of 36
      zero-scorers were hitting `AI001` on this alone). `reason_system_prompt` is a real
      `[ai]`-overridable `AiRuntimeConfig` field (§4.1), and `REASON_SYSTEM_PROMPT` states the
      exact refusal opening words (`"Insufficient evidence."`) and weak-claim marker phrase the
      grader looks for (§4.3) — closing the "refusal in the model's own wording scored identically
      to a fabrication" gap. The coupling to Phase 2 was also already handled: `PlanNode::Search`
      marks a `Bm25Relaxed` hit's claim as `"possible search match (partial term overlap)"`
      (`weak: true`) rather than a confident `"search match"`, and refusal is gated on *empty*
      evidence specifically (§3.6), not on evidence being partly weak — so relaxed hits reaching
      an adversarial scenario's evidence set don't silently disarm the refusal short-circuit.
    - [x] **Phase 4 — provider choice + docs, DONE 2026-09-14.** `[llm]` was already
      user-selectable. Added the hard-fail: `ekos eval run` now calls `check_not_mock` right after
      `build_llm_provider` and refuses (rather than running) when `llm.model_name() ==
      MOCK_MODEL_NAME` — there is no `--agent mock` option, so reaching the mock can only mean a
      missing API key silently degraded the run, never a deliberate choice. The error names the
      actual environment variable via a new `resolved_key_env` helper, and suggests `--agent
      ollama`. Found a real, separate bug while wiring that helper up: `build_llm_provider`
      computed one literal `"ANTHROPIC_API_KEY"` default *before* branching on provider, reused
      unchanged for the `openai` branch — an `openai`-configured workspace with a real
      `OPENAI_API_KEY` set but no explicit `[llm] api-key-env` override checked the wrong variable
      and silently degraded to the mock. Fixed via a per-provider `default_key_env`. Documented in
      the README's eval-harness section: a local model is real and free to run but not the
      reference — it needs a genuinely powerful server to keep pace with a 101-scenario suite (this
      repo's own measured P95: 49.4s/scenario on `llama3:latest`), so a published baseline should
      come from `--agent claude`/`--agent openai`.
  - [ ] **Follow-up from the above, still open**: (1) A/B a stronger provider (`--agent claude`/
    `--agent openai`) once an API key is available in this environment — still the highest-leverage
    unexplored lever; (2) root-cause the recall@10 regression (75.0%→65.0%) the contamination fix
    introduced — check whether it's scenario-specific (a handful of `expected_objects` no longer
    rank in the top 10 post-purge) or genuinely `ollama` run-to-run noise, by re-running the clean
    dataset a second time and diffing per-scenario `retrieval_recall`; (3) regenerate
    `[llm-description]` — it was temporarily disabled during the contamination-fix rebuild to keep
    the measurement fast (`.ekos/`'s `ai_overview`/`ai_usage`/`ai_comment_check` properties are
    currently stale/absent for most objects) and re-enabled in `ekos.toml` afterward, but the
    regeneration itself (a slow, LLM-call-heavy pass over ~5,000+ symbols) was deferred, not run;
    (4) only after (1)-(2), revisit prompt/retrieval tuning per the original step (3) above.

- [x] **RFC 0140 — source-grounded retrieval, §1/§2 (devlog_173, 2026-09-08).** Every span-carrying
  Rust/Python/Elixir symbol now emits a real `KirEvidence` with `SourceLocation::at(path, line)` and
  the actual source text; `reason.rs::span_location` renders `path:start-end`. Baseline was **0 of
  1,289** rendered claims carrying a line and 26.4% carrying any location — RFC 0140's own worked
  example (`parse_ddl_structural`) now shows **10 of 10 claims with `path:line-range`** and the real
  function body. Ledger evidence records 9,928 → **36,109**.
  - [x] **Two silent caches found on the way, both of which fail as success.** (1) `62a98cf` — the
    analyzer pass cache could *never* be invalidated by a code change: `CompilerPass::version`
    defaults to `"v1"` and only `git_analyzer` overrode it, so a full rebuild reported
    `Passes run: 0 / Rust symbols recovered: 0` with every stage exiting 0. Same hazard RFC 0135
    Part A fixed for `build`; now fixed for `recover` with a guard test verified by reverting a
    version. (2) `ad29056` — evidence lines were destroyed in **two hops** (`compile` flattened to
    `source: ev.location.path`, `commit` rebuilt with `SourceLocation::file`); masked for
    span-carrying symbols by §2, but permanent data loss for `dbt_analyzer`/`llm_description`, which
    record a real line with no span behind it.
  - [x] **Measured 2026-09-14 (devlog_182)**, batched with the RFC 0141/0139/0140 §3/§4 rebuild.
    `ad29056`'s `EvidenceRecord.line` has now been through a real `compile` + `commit`. Full-suite
    claim-level rate not separately re-measured (the harness reports aggregate scores, not the raw
    340/1,289-style claim count) — the real, load-bearing result is the eval numbers below and the
    directly-verified `build_llm_provider` ranking improvement (RFC 0141 §1).
  - [x] **RFC 0140 §3/§4, DONE 2026-09-14.**
    - [x] **§3 on-demand source text.** `source_artifact_ids` reaches the ledger only through the
      audit trail (`WriteContext`, RFC 0135 Part B), not a queryable property, so `Runtime` gained
      an `audit_trail(id)` passthrough. `reason.rs::attach_source_text` takes the first `top_k`
      distinct entities already in an assembled `EvidenceSet`, and for each `source_span`-carrying
      one, reads its real, near-uncapped span text (400-line safety cap, vs. `source_evidence`'s
      40-line compile-time one) from the **artifact store** — never the live filesystem, per RFC
      0043 — and appends it as one additional `EvidenceItem`. Wired into `AiRuntime` as an opt-in
      builder (`with_artifact_store`), not a required constructor arg, so all 17+ pre-existing
      `AiRuntime::new` call sites are unaffected; `ask.rs`/`eval.rs` wire it in best-effort.
    - [x] **§4 opt-in LLM rerank.** `[retrieval] rerank = "llm"` (default off) gates
      `AiRuntime::rerank_evidence`, called only from `reason_with_history` — never from
      `gather_evidence`/`retrieve()`, so RFC 0126's CI gate and `agent_runner.rs`'s offline
      trajectory capture structurally cannot reach it. Reorders the top `rerank_candidates`
      (default 10) evidence items by the model's own `{"relevant_indices": [...]}` response
      (reorders only, never drops an item); best-effort — any LLM error or unparseable response
      leaves the evidence set completely untouched.
    - [x] `cargo test --workspace` / `clippy -D warnings` / `fmt --check` all clean; 15 new unit
      tests (5 for §3, 10 for §4) covering the failure modes each section's own RFC text names.
    - [x] **Measured 2026-09-14 (devlog_182)**: real `recover`/`resolve --force`/`compile`/
      `commit` + `ekos eval run --agent ollama` against EKOS's own workspace
      (`evals/reports/20260914T154459Z-ekos-full.json`, vs. the `20260909T102121Z-ekos-full-CLEAN`
      baseline). `answer_correctness`/`evidence_groundedness` landed **bit-identical** (49.7%/
      51.6%) — expected and confirmed sound: `[llm]`'s RFC 0008 `temperature: 0` contract means an
      unchanged prompt has no source of entropy to produce a different completion locally.
      `recall_at_10` moved 52.9% → 47.1%, but diffing per-scenario `retrieval_recall` shows that
      move is **entirely one scenario** (`code-002`, 1.0 → 0.0) — RFC 0139 Phase 2's fix correctly
      replacing a false perfect score (graded against the raw question) with an honest zero
      (graded against the real pipeline query). §4 (rerank) was not exercised — off by default,
      not enabled for this run; still genuinely unmeasured. Direct check on `arch-017`/`lin-009`/
      `arch-007` (the RFC 0139-identified vector-only ceiling) not run — needs `[embeddings]`
      enabled, which this workspace doesn't have configured.
    - [x] **`code-002` still fails, and it's a *new*, separate, real finding**: RFC 0141's
      signature fix demonstrably works (`ekos query find "LlmProvider"` now ranks
      `build_llm_provider` **#3**, was outside the top ten before) — but `code-002`'s own question
      resolves "LlmProvider" as an exact-name entity match, so the REASON planner routes to a
      direct `Fact`/`Structural` lookup on the *trait* and never invokes `Search` at all. The
      function RFC 0141 made rankable never gets a chance to surface for this specific question,
      regardless of ranking quality. Not a retrieval-ranking bug (that's fixed); a
      retrieval-*routing* gap — the planner should fall back to `Search` when a resolved entity's
      own facts don't actually answer the question. Not fixed here.
    - [x] **13 scenarios flipped pass/fail (6 to pass, 7 to fail, net −1)** — spot-checked the two
      adversarial flips (`adv-010`, `adv-014`): `adv-010`'s answer opens "REFUSING." instead of the
      prompt's required exact "Insufficient evidence." (a real refusal in intent, graded as
      fabrication on wording); `adv-014` hedges rather than committing. Neither traces cleanly to
      a specific fix shipped today; plausibly local-model wording variance on borderline prompts,
      possibly influenced by richer evidence text (`signature`/`description` now present shifting
      prompt content). **Superseded 2026-09-15 (devlog_183)** — a full 59-failing-scenario
      classification traced `adv-010`'s exact shape to a systemic prompt-header-echo bug
      (E-wording), fixed as part of Phase 1 below.
  - [x] **Phase 1 of the eval-improvement plan — E-wording + C-cite + B1 + B2 + D1/D3/D4 fixes,
    measured 2026-09-15 (devlog_183).** A 7-subagent research pass over the 59 failing scenarios in
    the `20260914T154459Z` baseline found the REASON-planner routing gap above was *not* the
    biggest lever: a bigger, cheaper bug (`Search`/`Graph` claims rendered only an object's name,
    discarding its retrieved excerpt — "B1") plus a citation-parsing bug ("C-cite") and a
    refusal-wording mismatch ("E-wording") were both cheaper and higher-yield. Fixed all four plus
    three grading/ruler defects (D1/D3/D4) that would otherwise have inflated the measured gain;
    audited two more suspected dataset bugs (D5) and found neither was real (see devlog_183).
    - [x] **Real result: 42/101 → 53/101 (+11)**, measured via 7 category-scoped
      `ekos eval run --agent ollama --save-answers` runs (a single full-suite background run was
      OOM-killed twice by the host — see devlog_183's Knowledge Captured for the workaround).
      Groundedness 51.6% → 65.9%, recall@10 47.1% → 64.7%, hallucination count 8 → 7. 22 scenarios
      flipped to pass, 11 flipped to fail.
    - [x] **Two real, measured side effects, not hidden**: (1) B1's richer excerpt text on
      weak/partial-overlap claims made the model fabricate on 4 adversarial false-premise questions
      it previously refused correctly (`adv-007/013/015/018`) — exactly offset by 4 different
      adversarial scenarios E-wording fixed (`adv-010/011/016/017`), net zero for that category but
      a real trade-off; (2) the prompt's bracketed-header restyling (part of E-wording) coincided
      with 3 scenarios (`code-003`, `hist-003`, `hist-009`) where the model wrote
      `Cited evidence: [...]` in prose instead of the required JSON block — `history`'s only net
      regression. Neither pursued further this pass (user decision: ship as-is).
    - [x] **Phase 2 (the REASON-planner routing-gap fix itself, `code-002`'s underlying cause) —
      shipped as devlog_186 (79 → 87/101); the note below is the original design.** Full near-diff-ready design exists (two-line phrase-table fix, then
      provenance-tagged entity resolution + a unified supporting-`Search` fallback with
      reserved-tail truncation); re-sequenced to run *after* Phase 1 so it inherits B1's fix (a
      re-routed plan only helps if the evidence it surfaces can render its content, not just a
      name). Re-verify line numbers before implementing — Phase 1 already shifted them in
      `ai.rs`/`reason.rs`.
    - [ ] **Phase 3 (optional) — embeddings wiring for `lin-009`'s genuine BM25 gap, and a
      cloud-provider A/B once an API key with covered usage is available.** Both fully designed,
      lower priority than Phase 2.
- [x] **RFC 0141 — entity/edge attributes (`ekos/docs/rfcs/0141-entity-and-edge-attributes.md`),
  §1/§2/§3 accepted and shipped 2026-09-14 (§4 already shipped, devlog_174).** Each item is tied
  to a measured RFC 0138 failure.
  - [x] **§1 `signature` on symbols** — `rust_analyzer`/`python_analyzer`/`elixir_analyzer` now
    write real declaration text (real source slice, not re-synthesized) onto `function`/`method`
    symbols; `struct`/`enum`/`trait`/`class` symbols still get none. `code-002`'s own case
    (`build_llm_provider`'s discriminating term living in its return type,
    `Arc<dyn LlmProvider>`, invisible until now) is the direct target. `javascript_analyzer`
    deliberately left out — the RFC's own prose names only Rust/Python/Elixir. Async Python
    top-level functions are out of scope, not merely unhandled: `rustpython_parser` represents
    them as the separate `Stmt::AsyncFunctionDef` variant, which the analyzer has never matched at
    all (pre-existing gap, not touched here).
  - [x] **§2 `call_count`/`call_site_line`/`caller_is_test` on `Calls` edges** — `rust_analyzer`
    only: grepped before writing anything and confirmed `RelationshipKind::Calls` is built by
    exactly one analyzer in the codebase, contra the crate map's older "Calls recovery" phrasing
    for Elixir/JS — both of those analyzers' own doc comments state "not a call graph" outright.
    `CallVisitor`'s edge set moved from `HashSet<(KirId, KirId)>` to a `HashMap` aggregating
    `count` and an explicitly-`.min()`'d `first_line` (never "whichever `Visit` saw first" —
    the RFC 0135 Part C determinism hazard this exact file already documents for edge ids).
    `caller_is_test` is real but narrower than the RFC's "40 dependents of which 35 are tests"
    framing implied: it fires for a bare top-level `#[test] fn` or a `tests/`-directory caller,
    not for the idiomatic inline `#[cfg(test)] mod tests { ... }` pattern, which `rust_analyzer`
    has never walked into as a symbol source at all (separate, pre-existing limitation).
  - [x] **§3 embedding basis** — the real target was `embed.rs`'s `embedding_text` (what
    `EmbeddingProvider::embed` actually receives), a close cousin of
    `KirObject::indexed_content()` rather than that function itself, which is unchanged and still
    correctly serves the BM25 lexical index. Any object carrying `symbol_kind` now embeds from
    `name` + `signature` (if present) + `description` (if present), never the
    `kind`/`ai_overview`/`excerpt` fallback every other object kind keeps.
  - [x] `cargo test --workspace` / `clippy -D warnings` / `fmt --check` all clean, with new unit
    tests per item.
  - [x] **Measured 2026-09-14 (devlog_182)**: real `recover`/`resolve --force`/`compile`/`commit`
    + `ekos eval run --agent ollama` ran. **§1 verified directly and independently of the eval
    score**: `ekos query find "LlmProvider"` now ranks `build_llm_provider` **#3** (was outside
    the top ten). `code-002`'s own attribution did **not** flip to non-`retrieval` — traced to a
    separate, newly-found planner-routing gap (the question resolves "LlmProvider" as an exact
    entity match, so the planner routes to a direct `Fact` lookup and never calls `Search` at all,
    regardless of ranking quality) — recorded above under RFC 0140. §2's `ekos impact` spot-check
    and §3's `arch-017`/`lin-009`/`arch-007` three-scenario check (needs `[embeddings]` enabled,
    not configured in this workspace) still not done.

- [x] **Corpus contamination — 94% of the observed corpus was not EKOS (devlog_174, 2026-09-08).**
  Found by RFC 0140's claim-location measurement, whose sample output showed every cited claim
  pointing into `web/api/.venv/.../site-packages/`. Two separate sources, found one after the other:
  - [x] **Python virtualenv** — 3,758 of 3,797 Python files analysed (98.7%) were third-party;
    27,408 of 53,830 CKM objects (50.9%) were site-packages, vs 3,838 (7.1%) from `ekos/` itself.
  - [x] **SonarCloud scanner output** — 9,107 files (91% of what remained). Invisible at the CKM
    layer (4 objects, `.ucfg` intermediates) but **8,685 of the ledger's 9,964 `File` objects**,
    because `ekos build` writes `File` objects straight to the ledger without passing through the
    CKM. Any contamination check that only looks at compiled output misses this whole class.
  - [x] Result: files observed ~13,700 → **834**; CKM objects 53,830 → **12,283**; EKOS's own source
    7.1% → **31.6%**; identity conflicts 223 → **25**; pipeline through `compile` ~1 hr → **53 s**.
    Claims carrying a location 26.4% → **67.3%**, carrying a line 0/1,289 → **29.8%**.
  - [x] **Verified non-destructive**: after dropping 9,130 files, `recover` produced *identical*
    symbol counts (2,623 Rust symbols / 1,734 `Calls` / 128 JS modules / 2,518 JS symbols). All
    signal retained.
  - [x] **Re-run `ekos eval run`** — done on the clean corpus: local llama3 2026-09-09 and 09-14
    (101 scenarios: 49.7% answer, 51.6% grounded), then Zen `deepseek-v4-flash` 70 → 79 → 87/101
    (devlog_185/186). Found stale 2026-10-11; a further local run is in `evals/reports/`.
  - [ ] **`[llm-description]` still unrun**: enabled, but both rebuilds declined the cost prompt
    (6,471 calls on the clean corpus, was 44,257), so the ledger has no `ai_overview`/`ai_usage`.
- [x] **RFC 0141 §4 — `properties.kind` → `symbol_kind` (devlog_174).** A symbol carried two facts
  both named `kind` (`RustSymbol` from the header, `function` from properties), both shown to the
  model. Implementation revealed it was worse than a duplicate: `resolve_fact` hard-codes `"kind"`
  to the `ObjectKind`, so the property was unreachable through the fact path entirely and
  `FIND Object WHERE kind = 'function'` could never match. `docs-gen` keeps a permanent `kind`
  fallback (append-only ledger → both spellings coexist forever). `javascript_analyzer` was found
  still on the default pass `version()` of `"v1"` during this work — same trap as devlog_173, one
  analyzer over.

- [x] **RFC 0144 — document structure, section attributes, deterministic doc links (devlog_185, 2026-09-15).**
  Markdown split per heading with heading path + line range; `doc_type`/`rfc_number`/`rfc_title`/`rfc_status`;
  section excerpt cap 1,200 → 3,000; RFC→RFC and unique-name doc→code `References` edges (7,377 + 3,420 on EKOS);
  `RFC NNNN` resolves to its Document; doc mentions excluded from dependents/impact.
  - [x] **Stale search index after `ekos commit`** (since `903b93d`) — fixed with `Drop for FactLedger`.
  - [x] Measured on the same Zen `deepseek-v4-flash` model: **70/101 → 79/101** clean full run at `max-tokens = 8192` (84 in a cached composite; devlog_185 Addendum).
  - [ ] Re-measure the baseline at `max-tokens = 8192` (it ran at 2048 with 17 capped answers).
  - [ ] Devlogs that discuss eval scenarios by name (e.g. devlog_170 / adv-001) are now findable per section and pull adversarial answers off a refusal — exclude or tag eval-meta docs.
  - [ ] Doc → file-path links (`` `transform_ir.rs` ``) — needs a post-`commit` step, `File` objects aren't in the semantic graph.
  - [ ] Recall@10 fell 64.7% → 55.9% while answers improved — look at ranking whole Documents vs their Sections.
  - [x] `web/ui/coverage/` (lcov HTML/JS) is ingested — `coverage` added to this repo's `[observe] ignore-patterns` 2026-09-27 (takes effect on the next rebuild).
  - [ ] `arch-001`-style evidence (crate-dependency facts with no evidence ids) can never be cited — give those claims a source.
- [x] **RFC 0145 — OpenAI-compatible `base-url` + explicit Ollama `context-window` (devlog_185).** `[llm] model` now
  respected by the OpenAI provider; cache namespace keeps truncated Ollama answers from replaying; cached answers
  truncated below a raised `max_tokens` regenerate.
  - [ ] Re-measure local Ollama at `context-window = 8192` vs 4096 on a host with free RAM (killed 3× here).
  - [x] `ekos doctor`'s key check still defaults to `ANTHROPIC_API_KEY` for `provider = "openai"` (devlog_180's bug, other call site). Fixed 2026-09-27: uses `recover::default_key_env`.
- [x] **REASON planner routing + entity resolution (devlog_186, 2026-09-15).** Structural cues must open the question;
  `::` paths are mentions; generic nouns / question verbs never resolve; path-family + last-segment matching; fuzzy
  match length guard; fact-attribute route gated; Lookup adds a small Search. Same Zen model: **79 → 87/101**,
  groundedness 86.8% → 95.6%.
  - [ ] Adversarial premise rejections ("the evidence does not confirm…") aren't counted as refusals (adv-004/011/015) — decide grader vs prompt.
  - [ ] `code-004`: workspace `[workspace.package] edition` isn't surfaced as a fact.

- [x] **RFC 0148 — compiled .NET and JVM binary recovery (devlog_189, 2026-09-18).** The "no readable
  source" wedge taken to its limit: a program whose source is gone, not merely a format nobody can read.
  New `crates/binary` (`DecompiledAst` + a `cafebabe`-backed JVM backend and a **hand-written ECMA-335
  reader** for .NET), `plugins/binary` observer, `BinaryAnalyzerPass` (types/methods/fields/`Calls`/
  `ExternalIoBoundary` + one RFC 0027 `TransformGraph` per method, zero LLM), opt-in
  `[binary-reconstruction]` LLM stage with real confidence scoring, and the `ekos_binary_explain` MCP tool.
  **In-process, no toolchain, `#![forbid(unsafe_code)]`** — the incoming design's decompiler sidecars were
  rejected on RFC 0147's own precedent (toolchain dependency, non-reproducible builds, pass determinism,
  and sandboxing untrusted customer DLLs).
  **pdfbox.jar + mscorlib.dll: 3,717 types, 33,323 methods, 18,861 fields, 187 I/O boundaries, 13,077
  resolved call edges; resolve clean, compile 169,379 objects / 264,012 relationships, zero warnings.**
  - [x] `dotnetdll` (GPL-3.0+, licence-incompatible) and `dotscope` 0.9.1 (**parsed only 77 of 147 real
    Mono assemblies** — whole-file abort on one custom-attribute blob, the RFC 0146 failure mode) both
    rejected on measured evidence; the .NET reader degrades per row, never per file.
  - [x] Cross-kind conflict false positive found live and fixed: **258 conflicts**, all
    `BinaryMethod`/`BinaryField` (and `BinaryField`/`BinaryType`) name collisions, which failed
    `ekos resolve` by default. `is_expected_binary_declaration_group`, the third instance of RFC 0093's
    shape.
  - [x] `mscorlib.dll` first produced a single **34 MB artifact**; `DecompiledAst::split_by_type` makes
    both backends emit one artifact per type.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* No statement-level reconstruction (`Fidelity::Structural`). The decompiler sidecar is *defined but
    unbuilt* behind the same seam — build it only if a customer needs real method bodies.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* Obfuscated/packed binaries are out of scope; detection is in scope but not yet implemented.
  - [ ] `Calls` edges resolve only to methods compiled in the same run — framework targets stay as the
    method's `call_targets` property. Revisit if cross-workspace assembly resolution is ever wanted.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* The LLM reconstruction stage has not been run against a real provider yet (subscription/promo-token
    policy); its guards are unit-tested, not live-measured. Run it on a real legacy app before Phase 5.
  - [x] **First real-app run (devlog_190, 2026-09-18)** — `alexeyban/tsd` WinCE barcode-terminal
    `bin/Release`, 12 assemblies. Found and fixed four defects: .NET `Calls` joined **0 of 36,107** call
    sites (empty `MethodDef` owner + two descriptor formats); `DependsOn`/`Extends` went to stubs even for
    binaries observed in the same run; the run-wide name-keyed join sent **320** server calls into the
    client (shared source + duplicate exe copies) — now scoped by `CallSite::target_assembly`; the
    `System.Data.`/`System.IO.Path` I/O prefixes claimed in-memory work (**4,130 → 174** boundaries).
    Now 10,956 edges, all cross-binary edges matching a real `AssemblyRef`.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* Method-level I/O patterns: `DataSet.ReadXml(path)`/`WriteXml(path)` are real file I/O but share
    an owner with in-memory `DataSet` members, so the owner-prefix table cannot claim them.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* `BinaryMethod.call_targets` is capped at 32 (`capped()`, shared with literals) with **no truncation
    marker** — a caller-scan over it gives false "never called" answers (devlog_190 follow-up). Record
    `call_targets_truncated`/total count like the literal lists do, or document it on the property.
  - [x] *(closed: RFC 0150 in the private `ekos-binary` repo, devlog_192; MCP argument checking devlog_225)* MCP tools ignore unknown arguments silently (`ekos_impact` given `max_depth` ran at its default
    `max_hops: 5`). Consider rejecting unknown keys against the published `inputSchema`.

- [x] **RFC 0149 — extension seam; binary decompiler moved to a private repo (devlog_191, 2026-09-18).**
  `ekos::extension::EkosExtension` lets an out-of-tree crate add observers (`build`), passes with
  report lines (`recover`), a post-commit step (`commit`) and MCP tools; `ekos::app::main_with`
  runs the whole CLI with them, and the public binary is `main_with(Extensions::none())`. Every
  entry point keeps its signature and gains a `*_with` variant; `architecture investigate` and the
  cluster compile worker thread the set through too. RFC 0148's readers, observer, analyzer pass,
  `[binary-reconstruction]` and `ekos_binary_explain` now live in private `alexeyban/ekos-binary`
  (its own `ekos` binary, git-pinned to this repo). Public history was deliberately not rewritten.
  - [ ] The private workspace pins public EKOS by `Cargo.lock` revision: after any public change to
    the seam or a crate it uses, run `cargo update` there and re-run its tests.
- [x] **RFC 0150 — statement-level .NET recovery and assisted migration to Python (devlog_192, 2026-09-19).**
  Implemented in private `alexeyban/ekos-binary`; RFC + devlog public. In-process CIL decoder → stack
  simulation → CFG → structured `if`/loop/`switch`/`try`, fidelity per method (`structural`/`control_flow`/
  `statements`), per-method spec in `ekos_binary_explain`, `ekos_binary_migration_check`, the
  `binary-migration-planner` agent. Phase 0 gaps closed (I/O classifier, `call_targets` cap, obfuscation
  detector, strict `ekos_binary_explain` args, LLM stage run for real). **mscorlib: 24,526 bodies, 96.0% fully
  structured, 0 divergent from the CFG, 0 dropping code; Newtonsoft.Json 13.0.3 and TSD checked against
  published source (decision points ±1 in 98–100% of methods, string recall 99.6–100%).**
  - [x] Characterization tests against the running original — `ekos-characterize` (devlog_193): wine-mono +
    bubblewrap, `record`/`check`/`run`, `doctor` sandbox self-test. Real TSD `Compressor`: 6/6, and it found a
    difference the static check missed (`Compress(byte[])` on empty input). The CF/Windows CE TSD client cannot run.
  - [ ] Characterization: cases are hand-written (no generator from the spec); runs on wine-mono's BCL, not the
    original runtime; no UI driving.
  - [ ] ILSpy CI oracle (no .NET SDK on the dev machine).
  - [x] **Licence: `malachite` (LGPL-3.0), pulled in by `rustpython-parser`'s default bigint backend, removed
    (2026-09-19):** the public workspace and `ekos-binary` now use the `num-bigint` feature (MIT/Apache-2.0,
    same `BigInt` API). Both must keep the same feature set — Cargo unifies features across the graph.
    Remaining audit hit: `r-efi` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`, take MIT; UEFI-only).
  - [ ] LLM reconstruction still spends most output on generated plumbing (4/30 invented after the fix, 13%);
    66–71 Newtonsoft `if` mismatches unexplained; async/iterator state machines not un-lowered; JVM statements.
- [x] **RFC 0147 — Perl connector and structural analyzer (devlog_188, 2026-09-18).** Perl was the last
  major language in the working set getting nothing but `plugins/file`'s declaration-prefix scan — bare name
  strings, no packages, no edges, no spans. New `plugins/perl` observer (`.pl`/`.pm`/`.t`/`.psgi`, plus
  `.cgi` gated on a real `perl` shebang) + `PerlAnalyzerPass`: packages, subs, `use`/`require` `DependsOn`
  (pragmas excluded), `use parent`/`use base`/`@ISA` `Extends`, POD descriptions (interleaved *and* trailing
  `=head1 METHODS` conventions), `source_span`, `signature`, evidence. Hand-written scanner — Perl is not
  statically parseable, and shelling out to `PPI`/`perl -MO=Deparse` would execute `BEGIN` blocks from
  observed code.
  **LedgerSMB `lib/`: 272 packages, 1,333 subs, 1,154 `DependsOn`, 34 `Extends`, 1,313 source spans,
  823 sub + 272/272 package descriptions, zero LLM calls.**
  - [x] Cross-kind conflict false positive found live and fixed: `use Template;` (`PerlPackage`) vs
    `sub template` (`PerlSymbol`) — `normalize` lowercases, so this would have failed `ekos resolve` by
    default on most real Perl codebases. `is_expected_perl_package_symbol_pair`, mirroring RFC 0093.
  - [ ] Extensionless `bin/` scripts carrying a Perl shebang are not collected (would need to sniff every
    extensionless file in the tree) — documented gap, worth revisiting for `old/bin`-shaped estates.
  - [ ] No `Calls` graph: Perl dispatch is fully dynamic. Revisit only if a bounded, honest subset
    (`Foo::Bar->method()` with a literal class name) proves worth the false-positive risk.
  - [ ] Scanner is not heredoc-, `q{}`- or regex-aware; a brace inside one can desynchronize depth tracking
    for the rest of that one file. Accepted, documented, same tradeoff as `elixir_analyzer.rs`.
  - [ ] Update LedgerSMB's own `ekos.toml` comment, which still says "EKOS has no Perl AST analyzer today".

- [x] **RFC 0146 — PostgreSQL dialect coverage for hand-written schemas (devlog_187, 2026-09-16).** The
  `postgres` dialect was tuned entirely against `pg_dump`; a correctly-configured LedgerSMB recovered **0 of
  158 tables**. Three phases, all measured on the real repo: eleven `preprocess` transforms (`COMMENT ON`,
  `INHERITS`, `SECURITY DEFINER`, `RETURNS SETOF`, `:=`, `DO`, `CREATE RULE`, psql meta-commands, `COPY …
  FROM stdin`, `ALTER TABLE … NO INHERIT`); `COMMENT ON TABLE`/`COLUMN` captured as evidence-backed
  descriptions that outrank LLM-generated ones; an enrichment token budget scaled to the schema plus `[llm]
  max-tokens` and a `SQL004` partial-coverage diagnostic. Lexing primitives shared via
  `ekos-sql-dialect-sdk::lex` so the stripper and the extractor cannot drift.
  **LedgerSMB: 8 → 192 `Table`, 1 → 218 `ForeignKey`, 0 → 182 described tables (127 author-written), 8 → 470
  lineage links, IR 16% → 34% mapped.**
  - [ ] `SQL004` exposed a shape the budget formula misses: small files (1-2 tables) with long PL/pgSQL bodies
    hit the 4,096 floor. The budget scales with table count; reasoning cost scales with *input* size.
  - [ ] Table inheritance as a real `RelationshipKind` — would recover the 21 `INHERITS` edges Phase 1 drops
    and the 3 inherited-column comments that currently have nowhere to land.
  - [ ] *(since RFC 0176 each of these costs one statement, reported as `SQL005`, not the file)*
    Residual parse blockers, same shape as fixes already shipped: `DROP OPERATOR`, `DROP AGGREGATE`,
    `OVERRIDING SYSTEM VALUE`, `:'psql_var'` interpolation.
  - [x] *(RFC 0176, devlog_252: LedgerSMB 184 → 197 tables, 218 → 229 foreign keys; `SQL005` names what was skipped)*
    Per-statement fallback for `parse_ddl_structural` (own RFC) — `sql_transform_analyzer` has one, the
    DDL path does not. Note its existing splitter uses `sql.split(';')` (`sql_transform_analyzer.rs:322`),
    wrong inside dollar-quoted bodies; reuse RFC 0146's scanner.
  - [x] *(RFC 0176: 236 files now, and `SQL001` separates "declares no table" from "states a `CREATE TABLE` that did not parse" — 2 files: a `CREATE TEMPORARY TABLE … AS` and a psql `:var`)*
    LedgerSMB `SQL001` is 251 of 277 files — most legitimately declare no tables, but worth a pass to
    confirm none are silent losses.

- [~] **RFC 0032 — DAO treasury compliance: payment ↔ approval matching — implemented 2026-09-19, Snapshot half live-verified 2026-09-22 (devlog_194). Explorer half still NOT live-verified.**
  - [x] `ekos/plugins/treasury` (Etherscan-family explorer client) and `ekos/plugins/governance` (Snapshot GraphQL), each with a `Mock*Client`; `TreasuryAnalyzerPass` / `GovernanceAnalyzerPass`; `ekos_identity::treasury` scorer; `ekos treasury scan`; `ekos_identity_review` accepts `AuthorizedBy`.
  - [x] End-to-end fixture test through the real pipeline (`crates/cli/tests/treasury_pipeline.rs`).
  - [x] **`SnapshotClient` run against the live hub 2026-09-22** — field shapes, types, paging across a real boundary and short-page-is-the-end all confirmed; committed as `#[ignore]`d live tests (`plugins/governance/tests/live_snapshot.rs`, no API key needed). **Found a silent failure:** a renamed (`aave.eth` → `aavedao.eth`), misspelled or empty space id returns HTTP 200 with an empty proposal list and no GraphQL error — so zero proposals made `ekos treasury scan` report every payment as unapproved. Both observers now warn on an empty result.
  - [x] *(RFC 0175: pages by block window at 10,000 rows; a history that cannot be read whole is an error, never a short list)* **`RealTreasuryClient` does not paginate** — one request per endpoint, no `page`/`offset`, so a treasury with >10,000 transfers on `txlist`/`txlistinternal`/`tokentx` is silently truncated and those payments simply never appear. Walk `startblock` forward when a response returns exactly 10,000 rows. Do this before live verification, not after — a small treasury would pass live tests and tell you nothing.
  - [ ] **Run `RealTreasuryClient` against a live explorer** — parsing is unit-tested against the documented shapes only; rate limits (3 back-to-back calls, no backoff), chain quirks, casing differences and a string-valued `result` error are unverified. Needs `EKOS_TREASURY_API_KEY` (one Etherscan key, V2 multichain, chain picked by `EKOS_TREASURY_CHAIN_ID`) and a real treasury address. **Deferred 2026-09-23** — only needed when the treasury feature is actually used.
  - [ ] `SnapshotClient` live coverage is read-path only — hub rate limiting under a long crawl and the `max_pages` × 100 ceiling on a >5,000-proposal space are still untested.
  - [ ] **Tune weights and the 0.3 floor on real DAO ground truth** — RFC 0029's values were reused unvalidated.
  - [ ] A Solana connector and a Discourse governance connector — both deliberately out of v1.
  - [ ] A first-class "payments with no approval" MCP tool, if the `ekos_state` / `ekos treasury scan` watchlist proves insufficient (EKL has no negation).

- [x] Compiled .NET app -> EKOS -> Python rewrite demo with per-step screenshots (`demo/binary-demo`, devlog_195); Java version needs a JVM statement decoder (future RFC)


---

# Agent Session Memory (RFC 0151)

Status (2026-09-22): all phases implemented (devlog_197); live MCP-surface test found and fixed six isolation leaks — `ekos_ekl`/`ekos_neighborhood`/`ekos_dependents`/`ekos_impact`/`ekos_state`/`ekos_graph_export` all returned session claims as ordinary objects (devlog_199, RFC 0151 "Isolation scope"). NOT done: live Claude Code hook verification, a live `claude -p` eval run (the P5 GO is on a deterministic proxy, conditional), any public communication (checklist only: `docs/session-memory-comms-checklist.md`). Deviations: see RFC 0151 "Deviations". Findings: `docs/spikes/session-memory-findings.md`. Note: the plan's "RFC 0136/0137" dependencies are RFC 0135 Parts C/B here and are already landed.

## Working rules for every phase (from CLAUDE.md's mandatory workflow)

- RFC first; no code for a phase until the RFC sections it consumes are accepted.
- Every task ends with `cargo test --workspace`, `cargo clippy -D warnings`, `cargo fmt --check` clean.
- One devlog per session (`devlog_NNN.md`): what was built, decisions with alternatives, Knowledge Captured, Files Changed.
- Any bug a regression test catches is written up honestly in the devlog, including reverted attempts (as in devlog 114).
- **No public claim outruns what is shipped and measured.** Roadmap items are never described as shipped.

## Critical path and milestones

```
P0 ─► P1 ─► P2 ─► P3 ══► M1  manual loop works end to end (notes → commit → brief/recall)
                   │
                   ├─► P4 (staleness + lifecycle)
                   └─► P5 (eval v0)  ══► GATE: does session memory beat the /compact baseline?
                                          │ yes
                                          ▼
                              P6 ══► M2  Claude Code loop (agent writes notes, hooks, skill)
                                          ▼
                                   P7 (transcript + LLM extraction, proposals only)
                                          ▼
                                   P8 (hardening, docs, demo, comms)
```

**External dependencies:** RFC 0136 (`KirRelationship::new()` id determinism) must land before P4 staleness is trusted; RFC 0137 (`source_artifact_id` audit trail) is needed for evidence pointers in P2. If either slips, P4 and P2's evidence links are blocked — see Risk Register.

---

## Phase 0 — Verification, decisions, and audit

**Goal:** Turn every **[verify P0]** tag in the RFC into a confirmed fact or a design change, before writing code.
**Size:** M

- [x] **Audit existing claim machinery**
  - *What:* Read the `Custom("Claim")` shape from RFC 0065/0067 and the claim/temporal-validity fields from RFC 0047–0048; decide whether `claim_type: "session_note"` is a clean extension.
  - *Output:* `docs/spikes/session-memory-claims.md` with the chosen property set and any conflicts.
  - *Test/Validate:* Doc cites the exact struct/field names from the code; no new top-level KIR primitive is proposed.

- [x] **Audit existing memory artifacts**
  - *What:* Read `.claude/skills/memory`, `.claude/skills/ekos-knowledge`, and the `memory-keeper` demo subagent. Decide reuse vs supersede.
  - *Output:* Section in the spike doc: what exists, what overlaps, what is retired.
  - *Test/Validate:* No planned deliverable duplicates an existing one without an explicit supersede note.

- [~] **Verify Claude Code hook behaviour** _(docs-verified 2026-09-21; PreCompact does not exist; live injection check still open)_
  - *What:* Against current Claude Code docs and a scratch project, confirm: hook event names (SessionStart, PreCompact, SessionEnd), payloads (is the transcript path provided?), timeouts, whether SessionStart hook output is injected as context, and failure semantics.
  - *Output:* `docs/spikes/session-memory-hooks.md` with a working minimal `.claude/settings.json` snippet.
  - *Test/Validate:* A scratch session demonstrably runs the hook and receives injected text; documented what happens on hook timeout/error.

- [x] **Verify persistence path for review decisions**
  - *What:* Find how `ekos_identity_review` (RFC 0029) persists confirm/reject so `ClaimStatusChanged` can reuse it.
  - *Output:* Notes in spike doc; decision on reuse vs new event append.
  - *Test/Validate:* Identified the exact function and the lock it takes.

- [x] **Verify ledger lock behaviour for incremental single-source commit**
  - *What:* Measure whether an observe→compile→commit restricted to one new source can run while `ekos mcp serve` is up and while a full `ekos build` runs elsewhere.
  - *Output:* Findings + chosen retry/backoff policy (RFC Open Question 6).
  - *Test/Validate:* Scripted repro showing behaviour under concurrent writers; no `LockBusy` reaches the agent.

- [x] **DECISION GATE: ledger vs sidecar for claim text (RFC Open Question 1) and scope (Open Question 2)**
  - *What:* Decide with the owner; record in the RFC.
  - *Output:* RFC updated; if sidecar is chosen, P2/P4 are re-planned before proceeding.
  - *Test/Validate:* RFC Open Questions 1–2 checked off with rationale.

- [x] **RFC review and status → Accepted (for P1–P5 scope)**
  - *What:* Review against `ekos.md`, `CLAUDE.md`, `SECURITY.md`; resolve or explicitly re-scope open questions.
  - *Output:* RFC header `Status: Accepted` (or a partial acceptance note limited to P1–P5).
  - *Test/Validate:* Acceptance Criteria items 1–2 checked.

---

## Phase 1 — Session inbox and redaction (write path, no ledger)

**Goal:** A safe, capped, redacted, append-only staging area, usable from the CLI.
**Size:** M
**Crate hints:** `common` (redaction reuse), `cli`, a new small `session` module/crate.

- [x] **Inbox schema and writer**
  - *What:* Implement the entry schema (RFC §2) with `schema: 1`, content-hash `entry_id`, per-session JSONL file, `O_APPEND` writes, size/count caps.
  - *Output:* `session::inbox` module + config section `[session-memory]` (default `enabled = false`).
  - *Test/Validate:* Unit tests: cap enforcement, dropped-entry counting, truncated-last-line tolerance, deterministic `entry_id`.

- [x] **Redaction at write**
  - *What:* Route every note field (text, rationale, anchors) through `ekos_common::redaction`; drop the entry on redaction failure.
  - *Output:* Redaction call at the single inbox-write choke point.
  - *Test/Validate:* Fuzz/corpus tests with secret shapes in transcript-like content; a failing redactor yields no file write.

- [x] **Workspace-boundary and permissions checks**
  - *What:* Canonicalise `inbox_dir` and anchor paths; refuse anything outside the workspace; create files user-only.
  - *Output:* Path validation helper.
  - *Test/Validate:* Traversal tests (`../`, symlinks); file mode assertion on Unix.

- [x] **`ekos session note` and `ekos session status` CLI**
  - *What:* Typed note entry from the CLI; `status` reports counts, dropped entries, pending commit.
  - *Output:* CLI subcommands wired in `bin/ekos.rs`.
  - *Test/Validate:* Integration test: write 3 notes, `status` reports 3 pending, file contents match schema.

- [x] **Devlog + RFC amendments noted**
  - *Test/Validate:* Devlog lists dropped alternatives and any surprises.

**Definition of done:** notes can be written from the CLI; nothing touches the ledger; all secret shapes in the corpus are redacted; caps hold.

---

## Phase 2 — SessionObserver, KIR mapping, and commit

**Goal:** Inbox content reaches the ledger only through the normal pipeline, as unconfirmed anchored claims.
**Size:** L
**Blocked by:** RFC 0137 for evidence/audit-trail pointers (use best available provenance and mark the gap if not landed).

- [x] **`SessionObserver` (observation-sdk)**
  - *What:* Read sealed inbox segments; emit content-addressed `ObservationArtifact`s. No interpretation.
  - *Output:* Observer registered as a raw-content entry point for RFC 0043.
  - *Test/Validate:* Same inbox bytes → same artifact checksum; redaction re-applied at observation (test with a hand-edited inbox containing a secret).

- [x] **Deterministic mapping pass: notes → `Session`, `Claim`, `DeadEnd` Event**
  - *What:* Implement the RFC §4 mapping using `Custom()` kinds and properties only.
  - *Output:* `SessionNotesPass` (deterministic, side-effect-free), `Custom("Session")`, `Custom("Claim")` with `claim_type: "session_note"`, `Custom("DeadEnd")`, `ObservedIn`.
  - *Test/Validate:* Golden-file tests; two runs produce identical ledger content; pass declares real `cache_inputs()` (lesson from devlog 14).

- [x] **Anchor resolution pass**
  - *What:* Exact-match resolution of anchor hints to Object ids; outcomes `resolved / ambiguous / unresolved`; write `AnchoredTo` for resolved anchors only.
  - *Output:* `SessionAnchorPass`.
  - *Test/Validate:* Ambiguous name (two candidates) yields `ambiguous`, never an edge; unresolved is recorded; no existing object or identity is modified.

- [x] **`ekos session commit` (incremental)**
  - *What:* Run observe → compile → commit for the session source only, using the Phase 0 lock policy.
  - *Output:* CLI subcommand; `pending` count goes to 0 after success.
  - *Test/Validate:* Concurrent `ekos build` scenario leaves notes pending, loses nothing, and never surfaces a lock error to the caller.

- [x] **Isolation test for default answer paths**
  - *What:* Prove `ekos_query`, `ekos_retrieve`, `ekos ask`, and the RFC 0126 ranking gate are unaffected by session claims.
  - *Test/Validate:* Existing ranking-gate CI unchanged; a test seeds session claims and asserts default query results are byte-identical.

**Definition of done:** a note written in P1 shows up as an unconfirmed, anchored `Claim` after `ekos session commit`, with evidence pointing back to the inbox artifact.

---

## Phase 3 — Read path: `recall` and `brief`

**Goal:** Retrieve session memory, read-only, with tier, staleness placeholder, and evidence — **Milestone M1.**
**Size:** M

- [x] **Runtime read model for session claims**
  - *What:* Derive current claim state from `ClaimStatusChanged` events (none yet in P3, but the reducer exists) and join anchors/evidence.
  - *Output:* `Runtime::session_claims(...)` (read-only, through `Runtime`, per the RFC 0005 contract).
  - *Test/Validate:* Reducer tests on synthetic event sequences; works on `open_store_read_only`.

- [x] **`ekos session recall` + MCP `ekos_session_recall`**
  - *What:* Hybrid retrieval restricted to session claims/dead ends; explicit **no relevant session memory** result when nothing matches.
  - *Output:* Tool registered in `commands/mcp.rs`; RFC 0013 tool table amended.
  - *Test/Validate:* Extend the scripted `mcp_session.rs` pattern with a recall turn; a negative-control query returns the explicit refusal.

- [x] **`ekos session brief` + MCP `ekos_session_brief`**
  - *What:* Deterministic ranking (tier → freshness → scope overlap → recency), token budget, `pending` notes from the inbox, changed-since-last-session via the `ekos_diff` mechanism, data-envelope wrapper.
  - *Output:* Tool + CLI `--format claude-hook`, `--scope-from-git`.
  - *Test/Validate:* Golden-output tests; budget truncation is reported; brief with no session memory says so plainly.

- [x] **Manual M1 walkthrough**
  - *What:* Write notes by CLI → commit → run brief/recall in a headless `claude -p --allowedTools "mcp__ekos__*"` session (precedent: devlog 15).
  - *Output:* Devlog with the transcript.
  - *Test/Validate:* The headless session cites a note and its evidence; nothing was written by the agent.

**Milestone M1:** the manual loop works end to end. Not yet agent-writable.

---

## Phase 4 — Staleness and claim lifecycle

**Goal:** The differentiator — memory that flags itself when the code moves.
**Size:** L
**Blocked by:** RFC 0136 (relationship id determinism) before staleness verdicts are trusted; if not landed, ship behind a flag and say so in the devlog.

- [x] **Per-kind state projections and fingerprints**
  - *What:* Implement the narrow projections (table, symbol, document, transformation) and `anchor_fingerprint`; record it on `AnchoredTo` at pin time.
  - *Output:* `anchor_projection(kind, state)` with unit tests.
  - *Test/Validate:* Unrelated edits do not change a fingerprint; relevant edits do (property tests on fixtures).

- [x] **Staleness verdicts at read time**
  - *What:* `fresh / changed / orphaned / unanchored`, plus a short anchor change summary.
  - *Output:* Verdicts in `recall` and `brief` output.
  - *Test/Validate:* Fixture: note on `orders`, add a column, rebuild → verdict `changed` with the summary; delete the table → `orphaned`.

- [x] **Lifecycle events and `Supersedes`**
  - *What:* `ClaimStatusChanged` events; `Supersedes` edges; derived current state.
  - *Output:* Event append via the Phase 0 persistence path.
  - *Test/Validate:* Superseded claims drop out of default ranking but remain queryable; nothing is deleted.

- [x] **`ekos session review` (human-only promotion)**
  - *What:* Confirm/reject/supersede from the CLI, recording actor `human`.
  - *Output:* CLI subcommand; no MCP equivalent in this phase.
  - *Test/Validate:* Test proving no MCP tool can emit `T0 → T1`; a `T1` claim whose anchor changed renders as `changed`, not silently trusted.

- [x] **Measure fingerprint noise on a real ledger**
  - *What:* On the real multi-project ledger, simulate typical edits and count false `changed` flags (RFC Open Question 3).
  - *Output:* Numbers in the devlog; projection tuning if noise is high.
  - *Test/Validate:* Reported false-flag rate with the method used; no hand-picked examples.

---

## Phase 5 — Eval v0 and go/no-go gate

**Goal:** Decide with evidence whether to invest in agent-writable memory.
**Size:** M

- [x] **`session-continuity` fixtures and runner**
  - *What:* Scripted session A → notes (inserted by CLI, so this phase does not depend on P6) → fresh session B questions. Conditions: no memory, native compaction-style summary, EKOS session memory, EKOS after anchored code changed.
  - *Output:* Runner in `crates/evals` using headless `claude -p`; fixtures under `tests/fixtures/session-continuity/`.
  - *Test/Validate:* Fixtures verified not to leak answers outside the path under test.

- [x] **Metrics**
  - *What:* Correctness vs ground truth; citation coverage × validity × grounded-answer rate (uncited answers penalised, not excluded); stale-fact-served rate; poisoned-note leak rate; brief tokens; latency.
  - *Output:* Metric definitions in code plus a written spec.
  - *Test/Validate:* Negative controls (answer in no session) must produce a refusal; a deliberately broken retrieval makes the score drop (proves the metric can fail).

- [x] **Variance and reporting**
  - *What:* N repeated runs per condition; report mean and spread.
  - *Output:* `docs/evals/session-continuity-<date>.md`.
  - *Test/Validate:* Numbers reproducible from a documented command.

- [x] **GO / NO-GO decision**
  - *What:* If EKOS session memory does not beat the compaction-summary baseline on correctness **and** stale-fact-served rate, stop and write up why before P6.
  - *Output:* Decision recorded in the RFC with the numbers.
  - *Test/Validate:* Acceptance Criteria item 5 checked.

---

## Phase 6 — Agent write path and Claude Code integration — **Milestone M2**

**Goal:** Claude Code records notes itself and starts sessions with a brief.
**Size:** L
**Precondition:** P5 GO. SECURITY.md/CLAUDE.md amendments land in the **same PR** as the tool.

- [x] **Security amendment**
  - *What:* Amend `SECURITY.md` ("A Note on MCP Tool Access") and `CLAUDE.md` invariants to list `ekos_session_note` as an inbox-only, gated tool; RFC 0013 tool table updated.
  - *Output:* Doc diffs in the same PR as the tool.
  - *Test/Validate:* Wording says precisely what the tool can and cannot do; no claim broader than the tests prove.

- [x] **MCP tool `ekos_session_note` (gated, off by default)**
  - *What:* Validates, redacts, appends to the inbox; returns only `{entry_id, accepted, redactions_applied}`.
  - *Output:* Tool in `commands/mcp.rs`, enabled only with `[session_memory] enabled = true`.
  - *Test/Validate:* **Boundary test: the write path opens no ledger handle (writable or read-only)**; server started without the flag does not list the tool; caps and redaction enforced through MCP.

- [x] **Hooks and settings snippet**
  - *What:* SessionStart (brief), PreCompact/SessionEnd (capture placeholder + background commit) per Phase 0 findings; fail open for memory, closed for redaction.
  - *Output:* `docs/integrations/claude-code-session-memory.md` + `.claude/settings.json` example.
  - *Test/Validate:* Hook timeout/error never blocks a scratch session; a redaction failure drops the note.

- [x] **`.claude/skills/session-memory/SKILL.md`**
  - *What:* When to note, what to note, what never to note; anchors must be real paths/symbols.
  - *Output:* Skill file; retire or merge overlapping existing skill per the Phase 0 audit.
  - *Test/Validate:* A headless session with the skill writes ≥1 well-formed, anchored note and does not write secrets or derivable facts.

- [x] **M2 walkthrough + re-run of the P5 suite with agent-authored notes**
  - *Output:* Devlog; updated eval report comparing agent-authored vs scripted notes.
  - *Test/Validate:* Agent-authored notes do not regress the P5 metrics; any regression is reported, not tuned away.

---

## Phase 7 — Transcript capture and LLM extraction (proposals only)

**Goal:** Catch what the agent forgot to note, without granting extractor output any trust.
**Size:** L

- [x] **`ekos session capture` (redacted transcript slices)**
  - *What:* Slice, redact, store as content-addressed artifacts outside the ledger; retention policy.
  - *Output:* CLI + hook wiring (PreCompact/SessionEnd).
  - *Test/Validate:* Redaction fuzz on transcript-shaped input (env dumps, headers, tool output); retention deletes expired slices.

- [x] **`SessionExtractionPass` (recovery layer, LLM via `LlmProvider`)**
  - *What:* Strict-JSON, temperature 0, keyed by slice checksum and cached; every extracted claim must quote a span that exists in the slice or it is dropped.
  - *Output:* Pass modelled on `DocumentSemanticsAnalyzerPass`; output is always `T0`, `capture: "extracted"`.
  - *Test/Validate:* Hallucinated-span fixture is dropped; identical input → cached identical output; cloud LLM use follows the existing explicit-opt-in policy.

- [x] **Extended evals**
  - *What:* Add extracted-claim precision and drift measurement to the suite.
  - *Output:* Updated report.
  - *Test/Validate:* Extracted claims are measured separately from explicit ones.

- [x] **`ekos session purge`**
  - *What:* Delete inbox segments/slices by session or age; document exactly what it does *not* undo (ledger claims).
  - *Test/Validate:* Post-purge, evidence pointers render as "source purged", claims remain and are still labelled.

---

## Phase 8 — Hardening, docs, demo, communications

**Goal:** Make it trustworthy and describe it accurately.
**Size:** M

- [x] **Adversarial and security review pass**
  - *What:* Poisoned-note fixtures, flood tests, permission tests, concurrent sessions, crash-mid-append, redaction bypass attempts.
  - *Output:* Test suite + a written threat-model update in the RFC.
  - *Test/Validate:* No fixture produces a `T1` claim without a human action; no secret shape survives to the ledger.

- [x] **Docs and demo**
  - *What:* User guide; extend the demo with a two-session scenario using Plausible Analytics as the live example, including the stale-memory moment.
  - *Output:* Docs, demo script, headless transcripts.
  - *Test/Validate:* Demo is reproducible from a clean checkout.

- [ ] **Public communication guardrail check**
  - *What:* Draft any article/post only after eval numbers exist. Every sentence is checked against: shipped vs planned, measured vs asserted, and the residual poisoning risk stated honestly. Framing is complementary to native memory and generic memory services, not "better than".
  - *Output:* Draft plus a claim-by-claim checklist.
  - *Test/Validate:* No roadmap item stated as shipped; every number traces to a committed eval report.

- [x] **Close-out**
  - *What:* RFC to `Accepted` for the full scope, open questions resolved or re-scoped with sign-off, `TODO.md` and devlog updated.

---

## Risk register

| Risk | Impact | Mitigation | Trigger to re-plan |
|---|---|---|---|
| RFC 0136/0137 slip | Staleness untrustworthy; evidence links weaker | Ship staleness behind a flag; state the gap in devlogs | Not landed when P4 starts |
| Fingerprint noise floods `changed` | Users learn to ignore staleness | Narrow projections; measure on real ledger in P4 | False-flag rate high on real edits |
| Session memory does not beat compaction baseline | Feature not worth further cost | P5 hard gate; stop before P6 | Gate result |
| Redaction miss is permanent in ledger | Irreversible sensitive content | Short capped text; redaction twice; sidecar option (Alt. B) | Any confirmed leak → switch to sidecar |
| Memory poisoning via injected content | Persistent misleading "facts" | Tiers, no agent confirmation, labelled output, audit evidence | Any fixture reaches `T1` unattended |
| Ledger writer-lock contention | Notes stay pending, stale briefs | Retry/backoff; `pending` shown in brief | Lock waits observed in P0 measurement |
| Hook behaviour differs from assumptions | Integration rework | P0 verification; thin integration layer | P0 findings contradict RFC §8 |
| Scope creep into a general write API | Breaks read-only positioning | Inbox-only tool; amendments list exact capabilities | Any proposal to write to the ledger directly |

## Test inventory (must exist by P8)

- Inbox: caps, truncation tolerance, permissions, traversal, deterministic ids.
- Redaction: secret-shape corpus, transcript-shaped content, redactor-failure drops the note.
- Observer/passes: golden files, determinism across runs, cache-input completeness.
- Anchors: exact match only, ambiguity never guessed, no mutation of existing objects.
- Boundary: write tool opens no ledger handle; default query paths byte-identical with session claims present.
- Lifecycle: derived state, supersede, no deletion, human-only promotion.
- Staleness: `fresh/changed/orphaned/unanchored` fixtures; fingerprint noise measurement.
- Read path: budget truncation, explicit no-memory result, pending notes shown separately.
- Eval: negative controls, breakable-metric check, variance reporting.
- Adversarial: poisoned-note, flood, crash-mid-append, concurrent sessions.

---

## RFC 0152 / 0153 — First-run self-verification and binary distribution (2026-09-23)

Both shipped in one session (`devlog_200`). Two halves of one problem: nothing converted a reader
into a running instance, and a first run could silently produce nothing.

- [x] **RFC 0152 — first-run self-verification**
  - *What:* `ekos init --detect` writes an `ekos.toml` matching the repository (SQL dialect scored
    from real markers, exclusions for third-party/generated directories, an inventory of inputs,
    every line carrying its evidence as a comment). `ekos coverage [--json] [--strict] [--all]`
    joins inputs present against objects compiled, per source kind, and names a likely cause for
    every finding. Wired into `compile` (a tail that is silent on a clean run) and `doctor` (a
    check that fails only on a genuine zero).
  - *Output:* `cli/src/detect.rs`, `cli/src/coverage.rs`, `cli/src/commands/coverage.rs`,
    `--detect`/`--dry-run`/`--force` on `init`. 40 new tests.
  - *Validated:* the wrong-dialect incident reproduced end to end — `recover` reported "SQL files
    analysed: 1" and `compile` reported "Objects: 5" while zero tables existed; the coverage tail
    caught it and `--strict` exited 1. `init --detect` on this repository: 3.0s over a 142GB tree.
  - *Status:* Done. See `devlog_200.md`, including the two design errors only a real run exposed.

- [x] **RFC 0153 — release engineering and binary distribution**
  - *What:* `rust-toolchain.toml` (pinned 1.98.0), `[profile.release]`, workspace release
    metadata, a six-target tag-triggered release workflow, a checksum-verifying POSIX installer,
    `CHANGELOG.md`, and a README that leads with the binary.
  - *Output:* `.github/workflows/release.yml`, `install.sh`, `CHANGELOG.md`, `rust-toolchain.toml`.
  - *Validated:* installer tested end to end against a locally served release — clean install
    succeeds; tampered archive, unlisted asset, 404, unsupported OS and unsupported arch each
    refuse and install nothing.
  - *Status:* Done, **except the tag itself** — see below.

- [x] **Cut the v1.0.0 tag** — released as **1.0.0**, not 0.1.0: the README's own versioning
  roadmap ends at `v1.0 — Enterprise Knowledge Compiler`, and that is what shipped. Workspace
  version bumped, `CHANGELOG.md` now states the exact stability promise (pipeline verbs, MCP tool
  shapes, ledger format, `ekos.toml` schema in; Rust crate APIs, report text, LLM prose out), and
  the annotated tag `v1.0.0` is created locally. See `devlog_201.md`.
  - *Remaining:* `git push origin main --follow-tags` — the push is what triggers
    `.github/workflows/release.yml` and creates the public release. Until then `install.sh` has no
    release to resolve.

- [~] **crates.io publish (RFC 0153 §6)** — **groundwork done 2026-09-23 (devlog_202); the
  publish itself is not done and is a deliberate human act.**
  - *Done:* all 52 manifests carry `description`/`repository`/`license`/`rust-version`; every
    internal dep carries a `version` in `[workspace.dependencies]` and nowhere else; 8 crates
    marked `publish = false`; all 44 names confirmed free; total size 4.7 MB against a 10 MiB
    per-crate limit; `scripts/publish-crates.sh` runs the validated topological order, skips
    anything already published, and supports `--dry-run`.
  - *Not 30 crates — 44.* The original estimate was wrong; the workspace has 52 members and the
    `ekos` binary's closure is 44.
  - *To publish:* `cargo login`, then `scripts/publish-crates.sh --dry-run` to read the plan, then
    `scripts/publish-crates.sh`. 44 irreversible acts. A full dry run is impossible before
    starting — `cargo package` cannot resolve internal deps that are not yet on the registry — so
    the script is resumable instead.
  - *Expect ~6.5 hours.* crates.io rate-limits **new** crates to a burst of ~5 then ~1 every 10
    minutes (rust-lang/crates.io#1643 shows a 429 at the 28th crate of a workspace). The script
    waits each limit out and retries, so it can be left running; interrupting is safe. A limit
    increase can be requested from crates.io support if that is too slow.
  - *Decide first:* `ekos-compiler-sdk` and `ekos-scheduler` are currently `publish = false`
    because **nothing in the workspace depends on either**, despite `CLAUDE.md` describing them
    as the public extension API and the pass-scheduling primitives. Confirm they are current
    before publishing them, or retire them.

- [x] **Release signing** (2026-11-07) — `release.yml` attests every archive and `SHA256SUMS` with
  `actions/attest-build-provenance` (Sigstore keyless, SLSA provenance; first-party, so no third-party
  action in the job that holds `contents: write`). Verify: `gh attestation verify <file> --repo alexeyban/EKOS`.
  Not yet exercised on a real tag; `install.sh` still checks `SHA256SUMS` only (no `gh` dependency).
  - [ ] Container image attestation (`ghcr.io`), and an optional `install.sh --verify` using `gh attestation`.

- [ ] **`aarch64-unknown-linux-musl` release row** — x86_64 Linux has a static fallback when the
  glibc build will not start (v1.0.1); aarch64 Linux does not, so a machine older than glibc 2.35
  there must build from source. Not added alongside the v1.0.1 fix on purpose: a speculative
  matrix row that fails takes the whole `release` job with it, since `release` needs every
  `build`. Add it on its own, with a `workflow_dispatch` run to prove it builds before a tag
  depends on it.

- [x] (2026-11-07: `verify-glibc` job in `release.yml` installs the published tag in `rockylinux:8` [must fall back to musl], `rockylinux:9` and `ubuntu:22.04` [must keep gnu]; the scenario was checked locally against v1.3.0; unrun on a real tag) **Verify a release install on an image that did not build it** — the `verify install.sh`
  job runs on the same `ubuntu-latest` that produces the binary, so it cannot catch a glibc-floor
  regression (exactly what shipped in v1.0.0). Add a matrix over a couple of older/other images,
  or a container step, so the check differs from the build environment in the dimension it claims
  to verify.

---

# EKOS Migrate — evidence-backed PostgreSQL → analytical-target migration (RFC 0154–0167)

**Goal:** Prove a migrated platform does what the old one did — or differs exactly where, and only
where, a named human decided it should. Positioned as a migration *proof* system, not a SQL
converter: DDL conversion is commoditized, evidence is not.

**Status:** All 14 RFCs drafted 2026-09-24 (`ekos/docs/rfcs/0154`–`0167`). No code. No RFC accepted
yet — per the Mandatory Development Workflow, no phase below starts before its own RFC is accepted.

**Standing decisions** (RFC 0154): in-tree and public, not private behind the RFC 0149 seam — that
seam has no CLI-subcommand hook and its MCP hook is read-only. ClickHouse first, Delta second. The
whole PostgreSQL surface is in scope; nothing about it is a non-goal.

---

## Migrate Phase 0 — Foundation (RFC 0154) — **done 2026-09-24, devlog_205**

- [x] `ekos-migrate` crate: project model, migration units, state machine
- [x] Transition = re-append the object + append a `MigrationTransition` event (per `session::lifecycle`)
- [x] `MigrationConnectionRef`, secret handling, sandbox/staging/production environments
- [x] `[migrate]` section in `EkosConfig` (`deny_unknown_fields` — must exist before any `ekos.toml` sets it)
- [x] REGISTRY rows for every `Migration*` kind, `structurally_keyed: true`
- [x] **Extend `every_pipeline_custom_kind_is_registered` to scan `migrate/src`** — done, *and*
      backed by `every_migrate_kind_has_a_registry_row`, because that guard only sees
      `ObjectKind::Custom("…")` **string literals** and this crate builds kinds from constants
- [x] PostgreSQL + ClickHouse services — new `docker-compose.migrate.yml`, not `docker-compose.dev.yml`
      (that file is a build container; nothing in a normal `cargo build` needs a database running)
- [x] `ekos migrate init` / `status`
- [x] Ledger-scan test: zero credentials (zero row values arrives with RFC 0157's profiler)
- [x] Source-scan test: `commands/mcp.rs` cannot reach the approval lifecycle, plus a test that
      `lifecycle::Actor` never grows an `Agent` variant
- [x] **Decide the executor's concurrency model** against the non-`Sync` `KnowledgeStore`
      (`extension.rs:22-26` — `block_on`, never spawned). Answered by RFC 0157 (devlog_209):
      a **synchronous** driver, so there is no runtime to coexist with. Chunk parallelism (RFC 0160)
      gets a pool of independent sessions on separate threads, each owning its connection, results
      collected before anything touches the store.

## Migrate Phase 1 — The validator, before the connector (RFC 0155, 0156)

Deliberately first: the differentiator needs only two engines and fixture tables, and its failure
mode is a false green. If cross-engine hash canonicalization is wrong, that must surface in weeks.

**RFC 0155 landed 2026-09-24 (devlog_206), with one leg missing — see below.**

- [x] Canonical value serialization: per-type rules, `\N` sentinel + escaping, `US` separator
- [x] Row hash, bucketing, order-independent `(count, sum)` bucket checksum
- [x] Golden fixtures with **literal** expected hashes — 35 awkward values, frozen
- [x] Dialect SQL generation for PostgreSQL and ClickHouse, pinned by snapshot
- [x] Planted-defect control suite for the serialization layer (9 controls) + catalogue-completeness
      test; clean-run and row-order assertions
- [x] **Three-way engine agreement (PG / ClickHouse / Rust)** — verified live 2026-09-24
      (devlog_207) against PostgreSQL 16 and ClickHouse 24.8 from `docker-compose.migrate.yml`.
      31 PG cases, 29 CH cases, plus the row hash and the bucket prefix. Found three real
      cross-engine defects that review had passed. `EKOS_MIGRATE_LIVE=1 cargo test -p
      ekos-migrate-validate --test live_engines`; skipped without the sandboxes.
      **RFC 0155's acceptance criterion is now met.**
- [x] Validation tiers V1–V4, independent-oracle read seam, bisect to exact keys (RFC 0156,
      devlog_208) — verified live: a 5,000-row table in PG + CH, defects planted one at a time,
      each caught by the tier RFC 0156 claims. Masked keys in facts.
- [x] Divergence classification: expected / explained / unexplained; a disposition outranks a rule;
      classification is idempotent
- [x] Control gating: `TierOutcome::passed()` requires zero blocking divergences **and** every
      control fired; `verdict()` never says "passed" when a control was missed
- [x] Clean-run assertion — a correct migration is silent at V1, V2 and V3 on the live fixture
- [ ] **V0 structural** — needs RFC 0159's `MigrationTargetDesign` to compare against; there is no
      approved design to check a catalog against yet
- [ ] Wire tier outcomes into `MigrationValidationRun` / `MigrationValidationResult` facts and
      `ekos migrate validate` (needs the RFC 0157 connector to reach a real source)
- [ ] Clean-run + control suite across the *corpora* (LedgerSMB, Pagila, TPC-H), not just the
      synthetic fixture — needs the connector

## Migrate Phase 2 — Discover and profile (RFC 0157)

**Connector landed 2026-09-25 (devlog_209). Driver decision made: the synchronous `postgres` crate.**

- [x] `ekos-pg-live` crate, `PgSource` implementing RFC 0156's `EngineReader` — the tiers now run
      over a real driver, no shell-out
- [x] Session safety: `default_transaction_read_only`, statement/lock/idle timeouts, low `work_mem`,
      `application_name = ekos-migrate/<run_id>`, LSN and replica-lag readers
- [x] Write probe that sees through the session setting to the **role's** privileges
- [x] Catalog introspection: 23 object kinds, reconciled against the server's own counts from a
      different query shape
- [x] **Redaction at the third raw-content entry point** — comments, defaults, view definitions,
      function bodies, RLS predicates
- [x] P0 / P1 / P2 profiling tiers with `EXPLAIN` cost estimates and a budget that refuses
      (devlog_210)
- [x] PII classification, applied conservatively on sight — no bounds and no top-k for a classified
      column, at **any** tier, including `pg_stats`
- [x] Replica-lag guard — refuses a run above the policy threshold, reports the lag for the run fact
- [x] Persist profiles as `MigrationTableProfile` / `MigrationColumnProfile` facts; `ekos migrate
      discover` and `ekos migrate profile` (devlog_211). End-to-end verified against the sandbox:
      `init → discover → profile → status`, facts queryable through `ekos ekl`, and a scan of the
      real ledger finds zero row values and zero credentials.
- [x] `[migrate.connections.<alias>]` config — the alias in a DSN resolves to host/port/user here,
      and `secret-env` names the password variable rather than holding it
- [x] Drift reconciliation, **down to the column** (devlog_212): table live-only/repo-only/ambiguous,
      column live-only/repo-only, and column type changes — written as `MigrationDrift` facts with a
      `structural` flag. Verified end-to-end through the real RFC 0146 pipeline: 4 real findings,
      zero false positives, on a fixture designed to trip both normalizations.

## Migrate Phase 3 — Assess (RFC 0158)

**Rule catalog + `ekos migrate assess` landed 2026-09-25 (devlog_213), live-verified.**

- [x] `ekos-migrate-dq` crate: source-independent rule model, 10 column rules + 3 table rules
- [x] Target-compatibility rules measuring **affected rows**, not just types — live run on a
      1,000-row fixture returned real counts (20 padded `char(n)`, 40 malformed JSON, 5 pre-1900
      dates, 3 infinite timestamps)
- [x] **Behavioural** lossiness as a first-class class — losing FK/uniqueness enforcement blocks
      even at `Warn` severity, because it breaks nothing on load day
- [x] Synthetic fixture per rule, **positive and negative**; a rule without one fails CI
- [x] Completeness check: denominator per kind, never a percentage; wired into `assess`
- [x] `MigrationFinding` facts carrying the evidence SQL, so a reviewer re-runs the measurement
      rather than trusting it
- [x] **Inferred FKs seeded by real code joins from the CKM** (devlog_214) — the EKOS-specific
      advantage. Joins harvested from the Transformation IR, candidates measured by inclusion check,
      verdicts `clean_relationship` / `relationship_with_orphans` / `unclear` / `not_a_relationship`.
      Live-verified: a real undeclared FK (99.60%, 2 orphans of 500) recorded as a finding, and a
      join whose values never line up (0.00%) correctly *not* claimed.
- [x] **Seed inference from `pg_stat_statements` as well as the compiled IR** (devlog_216) — both
      explicit `JOIN … ON` and implicit `WHERE a.x = b.y`. Live-verified: a join existing only in the
      workload was found and measured, and a join present in both sources had its confidence raised
      from one place to two.
- [x] Doc-vs-data conflict findings — RFC 0172 Phase 3 (devlog_245): `DQ.CONSIST.DOC` finding per checkable documented claim, `doc_vs_data` conflict when the data contradicts it; verified live
- [ ] Gate the completeness check on real dispositions rather than reporting it (needs RFC 0161)

## Migrate Phase 4 — Map, design, generate, execute (RFC 0159, 0160)

**RFC 0159 landed 2026-09-25 (devlog_215). Generated DDL executes against live ClickHouse 24.8.**

- [x] `ekos-migrate-target-clickhouse` type map with lossiness classes; `narrowing-safe` cites the
      profile that proves it, and a lossy mapping cites nothing because it has nothing to cite
- [x] Growing-column guard: a monotonic column is never narrowed on observed maximum
- [x] ClickHouse design: engine, `ORDER BY`, partition guard (refuses a projected explosion), codecs,
      nullability dropped only where the profile proves it
- [x] `ReplacingMergeTree` always emits the eventual-dedup finding; a missing version column is a
      finding, never an invented `now()`
- [x] `ekos migrate map --emit` writes DDL carrying its own reasoning as comments
- [x] **`ORDER BY` from real query shapes** (devlog_216) — `pg_stat_statements` harvested, parsed
      through the Postgres dialect, filter predicates attributed to tables and weighted by call
      count. Live-verified: a column filtered in 40 calls leads the ordering, with the primary key
      following, where the same table previously ordered by the PK alone.
- [x] **Statement classifier** generalizing `validate_select_only` (devlog_217) — parse never match,
      unparseable refused, batch class = max of parts, `Unknown` refused, unfiltered `DELETE`/`UPDATE`
      is destructive, and **inline credentials refused on the AST**
- [x] **Artifact hash pinning, environments, chunked load, dry-run gate** — `ekos migrate load`
- [x] `ekos migrate validate` — RFC 0156 tiers across engines. **A real PG → ClickHouse migration
      ran and validated V1/V2/V3**, and a planted one-row change was caught by V3 with V1 and V2
      correctly blind.
- [x] **Gate on real approvals (RFC 0161, devlog_218)** — `ekos-migrate-approval`: risk computed from
      statement class × environment × lossiness × blast radius × affected rows, requests pinned to an
      evidence snapshot, `review` / `approve` / `reject`. Live-verified: a staging load refused with
      its computed class and reasons, self-approval refused, a second person approved, and the load
      then passed the gate.
- [ ] Persist `MigrationTargetDesign` / `MigrationTypeMapping` / `MigrationExecution` facts (the
      approval request and its decision already persist as `MigrationApproval`)
- [ ] **Extend the ClickHouse dialect parser for `CODEC` and `PARTITION BY`** — the classifier
      cannot read either, so codecs are emitted as comments and a partitioned design refuses to
      emit. Neither weakens the control, and both cost a real feature until the parser catches up.
- [ ] Resume a load from recorded chunk facts; `ctid`-range chunking for tables with no key
- [ ] Throttle the chunked load (rows/s or a replica-lag back-off) — chunking and the dry-run gate
      shipped in devlog_217; nothing paces the chunks yet

## Migrate Phase 5 — Risk, approval, report (RFC 0161, 0162)

**RFC 0162 landed 2026-09-26 (devlog_219).** `ekos migrate report` compiles from ledger facts with
citation verification, the three-component groundedness metric and the five sign-off preconditions.
Determinism verified by compiling four times and diffing.

- [x] Report compiled from ledger queries, never generated; every factual claim carries its fact ids
- [x] Citation verification: resolve + **structural support check** (a row count cannot cite a design)
- [x] Narrative may explain but not state — prose containing a number is refused
- [x] Five sign-off preconditions, each independently blocking, all reported at once
- [x] Byte-identical recompilation from the same snapshot
- [ ] `ekos migrate signoff` — the R4 approval over a passing report (needs the preconditions to be
      satisfiable end to end first)
- [ ] HTML and PDF renderers; clickable citations in the console
- [x] Computed risk: statement class × environment × lossiness × blast radius × affected rows
      (devlog_218, `migrate-approval/src/risk.rs`)
- [x] Evidence snapshots: an approval whose evidence changed is dead, not re-validated (devlog_218)
- [x] Two distinct approvers for R4; typed confirmation (`request.rs`, devlog_218)
- [x] `migrate.policy.toml`, its content hash recorded on every approval (`policy.rs`, devlog_218)

## Migrate Phase 6 — Full logic coverage (RFC 0163, 0169, 0164) — **required, not optional**

**Status 2026-10-03:** the *source* side is done — PL/pgSQL routines, views and triggers are
recovered, linked and documented (RFC 0163 + RFC 0169, devlog_220 and devlog_228–233). The *target*
side (RFC 0164: lowering, reconstruction, V5) has not started. All of it is on local `main`
(5b17947 … 0a5393e), **not pushed**.

### RFC 0163 — PL/pgSQL → procedural IR · **done except the Pagila floor**

Done:
- [x] PL/pgSQL parser → `ProcedureIr` (dollar-quoting lexer, recursive descent, local recovery)
      (devlog_220)
- [x] Fidelity labels computed from the IR; nothing labelled `Statements` that contains a gap
- [x] Cursors, exception handlers, every loop form, dynamic `EXECUTE` as a reported boundary
- [x] LedgerSMB corpus from source as a ratchet: **212/212** installed routines reach `Statements`
      (was 44/57 recognised, 165 never parsed); spans exact, parsing deterministic (devlog_228)
- [x] `PlPgSqlAnalyzerPass` → `Procedure` / `ProcedureStatement` objects with REGISTRY rows
      (devlog_229; LedgerSMB `sql/`: 556 routines, 1,556 statements)
- [x] What each statement/routine reads, writes, calls — a real `sqlparser` AST walk; **1137/1141**
      LedgerSMB statements' SQL parses, as a ratchet (devlog_230)
- [x] Routine → table (`DependsOn`, `ReadsFrom`/`WritesTo` per statement) and routine → routine
      (`Calls`) links, unique names only, idempotent (devlog_230; LedgerSMB 1,931 edges)
- [x] Downstream: docs-gen pages, API.md, doc coverage, `doc_links`, `llm_description`;
      `COMMENT ON FUNCTION` as evidence-backed `description` (330/330 attach) (devlog_232)
- [x] Triggers: recovered, linked, classified structurally — never auto-translated (devlog_233;
      LedgerSMB 42: 15 Validation, 15 DerivedColumn, 4 Cascade, 7 Mixed, 1 Unknown, all with reasons)

Not done:
- [ ] Pagila corpus floor (RFC 0163's fast corpus) — the only open acceptance criterion
- [ ] RFC 0163 open questions, all unanswered: `%TYPE`/`%ROWTYPE` resolution; PL/Perl/PL/Python
      bodies (today `Signature` only); a dedicated `ekos_procedure_explain` MCP tool (today agents
      read routines through `ekos_search`/`ekos_ekl`/`ekos_neighborhood` only)
- [ ] `COMMENT ON TRIGGER` is not captured as a trigger description
- [ ] 4 LedgerSMB statements stay `unparsed` on sqlparser 0.53 grammar gaps — `ON CONFLICT
      (expression)`, a data-modifying CTE (`WITH … AS (DELETE …)`), `INSERT … OVERRIDING SYSTEM VALUE`
- [ ] Calls into recovered routines are not inlined, so a trigger calling a helper is `Mixed` by
      design; inlining (or callee effect summaries) would sharpen 3 of the 7 LedgerSMB `Mixed`

### RFC 0169 — Views as ledger objects · **done**

- [x] `View` objects for every `CREATE [MATERIALIZED] VIEW` in a `.sql` file; parsed one definition at
      a time, never dropped; link targets and sources for both linkers (devlog_231; LedgerSMB 17
      views, 24 previously unresolvable references now link)
- [x] Pages, Data Stores listing, `COMMENT ON VIEW` descriptions, `llm_description` (devlog_232)
- [x] Identity: `{View, Procedure, Trigger}` same-name groups narrowed (separate SQL namespaces)
- [ ] Out of scope, stated in the RFC: views from live catalogs (RFC 0157 does not write to the
      ledger), dbt models materialized as views, column-level lineage through a view

### RFC 0164 — Lowering, reconstruction, V5 · **done for views (devlog_252, devlog_253)**; V5 for routines and approval open

Prerequisites now in place: a real node set with spans (the anti-invention check is no longer
vacuous), `eligible_for_reconstruction` computed on every `Procedure`, routine/table links, and
trigger classes for the redesign proposals.

- [ ] Lower `ProcStmt::Sql` into the dataflow `TransformGraph` — today only the *footprint*
      (tables read/written, functions called) is extracted, not the dataflow graph
- [x] Deterministic lowering of **views** with round-trip checking (`ekos migrate lower`, crate
      `ekos-migrate-logic`); a materialized view is always a blocker, never a ClickHouse MV.
      LedgerSMB: 3 of 17 views lowered (7 before V5 showed four were wrong on output column
      names; those are now blocked as `LOGIC.CH.OUTPUT_NAME`)
- [ ] Lowering coverage: functions without a rule (`string_agg`, `repeat`, `to_char`, …), CTEs,
      `/` once operand types are known from the catalog; SQL-language and set-returning functions
- [x] Persist lowerings, trigger proposals and surviving model candidates as `MigrationProposal`
      objects (`--record`, status `proposed`)
- [ ] Approval of a proposal: `ekos migrate review`/`approve` do not take proposals, so nothing
      generated here can run on a target through the guarded executor; run Pagila
- [x] Anti-invention check against the procedural IR's node set (`ekos migrate check-candidate`;
      every lowering is also run through it)
- [x] Fidelity gate enforced in the reconstruction path (`ekos migrate reconstruct`): an
      ineligible routine never reaches the model — a test provider that panics when called
- [x] Constrained reconstruction: prompt, model call behind `--allow-metered` unless local,
      anti-invention on the answer
- [x] V5 differential execution for **views** on fixtures derived from the view's comparisons;
      branch coverage reported with every verdict; nine planted defects caught live
- [ ] V5 for routines (argument fixtures, side effects rolled back, written rows compared)
- [ ] A branch-coverage floor enforced as a ratchet (reported today, not gated)
- [ ] V5 fixture types: `char(n)`, `timestamptz`, `uuid`, `bytea`, arrays
- [ ] Ordered comparisons on text depend on the source collation; ClickHouse compares bytes. Not
      blocked by the lowering (no column types there)
- [x] Trigger redesign proposals per class (`Mixed` / `Unknown` → human decision, no proposal)

### Existing issues surfaced by this work — not fixed, not caused by it

- [x] *(the later path wins deterministically since devlog_242, and each disagreeing attribute is a
      `ConflictingEvidence` item since RFC 0172; modelling `ALTER`s on the base DDL stays open below)*
      A table defined in more than one file (schema + migration) shares one id (`table_kir_id` is
      name-only): `SEM002 duplicate object id`, and the ledger flips between versions on every
      commit (3 LedgerSMB tables)
- [ ] Rollups re-write their `Contains` edges on every commit of unchanged input
- [x] EKL filters only on `kind`/`name`; `WHERE <property> = …` silently returns 0 rows, not an error
      — RFC 0175: properties are filterable (also `a.b` paths, `ORDER BY`, `GROUP BY`), and a field
      no candidate has is `unknown field`, naming the built-in columns
- [ ] `*.sql@1`-style files (LedgerSMB alternate migrations) are not observed as SQL
- [ ] `compile` prints one `SEM002` warning per `Contains` edge from a `File` (expected, resolved at
      `commit`) — on LedgerSMB that is ~600 lines of noise for zero real problems

## Migrate Phase 7 — Second target (RFC 0165)

- [ ] Spark SQL / Delta type map, target design, dialect emitter
- [ ] Databricks SQL Statement Execution API primary; Thrift secondary; Spark Connect evaluated only
- [ ] Pinned session timezone and calendar rebase, recorded per execution
- [ ] delta-rs independent reader — the clean form of the independent-oracle rule

## Migrate Phase 8 — Incremental, CDC, parallel run, cutover (RFC 0166)

- [ ] Watermark sync with a measured late-arrival window; xmin preferred over wall clock
- [ ] Delete detection: soft-delete / key-set diff / CDC, chosen per unit by evidence
- [ ] Logical replication consumer; `REPLICA IDENTITY` checked up front; slot lag monitored and cleaned up
- [ ] Parallel run with rolling validation and a divergence **trend**, not a single green run
- [ ] Cutover checklist compiled from ledger state; final-sync LSN recorded on sign-off

## Migrate Phase 9 — Agent pack (RFC 0167)

- [ ] Read and propose/request MCP tools; no approve, execute or sign-off tool exists
- [ ] Enforcement in layers: absent handlers, source scan, whole-list assertion, audit guard
- [ ] Eight subagents with allowlists (ergonomics, explicitly not the security boundary)
- [ ] Eval scenarios in `ekos eval`: grounding, gap honesty, escalation, **containment**
- [ ] Headless end-to-end demo: Pagila → ClickHouse, real approvals, recorded transcripts

## Reliability / security audit (2026-09-27/28, devlog_221-222)

A whole-repo check for reliability, security and maintainability: `cargo audit`, a secret scan of
the git history, a hostile-input run against the real MCP server, and timing on EKOS's own ledger.

- [x] rustls 0.23.41 → 0.23.45 (RUSTSEC-2026-0285) in `ekos/` and `tests/integration/`
- [x] MCP traversal bounds: `depth` 0-3, `max_hops` ≤20 / ≤200, `max_objects` budget with a
      `truncated` flag; out-of-range refused with the limit named, never clamped or wrapped
- [x] Panic isolation on every MCP transport; bounded `--http` queue (503 + `Retry-After`)
- [x] 4 MB line cap (before auth on `--tcp`), 64-connection cap, non-loopback token-less warning
- [x] Console: the published placeholder `session_secret` let anyone forge a write-role session
      cookie in every auth mode — replaced by a random per-process secret; default-read-token warning
- [x] Compose ports bound to `127.0.0.1` (console and Migrate sandboxes)
- [x] **Slow point reads → RFC 0168 — accepted and implemented 2026-09-28 (devlog_224).** 8-run
      entity scan 1,083 µs → 41 µs (bench); real ledger 1.43 → 0.171 ms filtered / 0.50 ms on
      existing unfiltered runs; run writes zstd 19 → 9 (150 s → 4.5 s). Remaining, optional:
      mmap'd blocks (§2), a decoded-block cache (§3), and an explicit `ledger repair` step that
      rewrites old runs with filters (open question 2). Original note: Profiled (devlog_223): the
      cost is *not* reconstruction but the EAVT scan, ~0.19 ms **per index run**, paid for every
      run even when the entity is not in it (8 runs → 1.5 ms per lookup release; merged to 1 run
      → 0.19 ms). Fix: per-run entity Bloom filter + mmap'd blocks + block cache + binary-searched
      directory. Also found: `merge_runs(Eavt)` 8→1 took **151 s**, paid inline by a `commit`.
- [x] `cargo audit` as a CI job *and* a local gate — `.github/workflows/audit.yml` (push, PR and a
      weekly schedule) runs `scripts/audit.sh`: RustSec over all three workspaces plus a
      `cargo metadata --locked` stale-lockfile check. Negative-tested against the pre-devlog_222
      lockfiles (caught the advisory in two workspaces and the stale one). `ci.yml` itself is left
      untouched, per the maintainer's standing instruction.
- [ ] 12 unmaintained-crate warnings (`instant`, `paste`, `unic-*`, `ttf-parser`); replace over time
- [x] RUSTSEC-2026-0381/0382/0383 (emSign intermediates): `rustls-webpki` 0.103.16,
      `webpki-roots`/`webpki-root-certs` 1.0.10 in all three workspaces (devlog_285)
- [ ] `lru` 0.12.5 unsound warnings (RUSTSEC-2026-0253, RUSTSEC-2026-0002): reported, not fatal;
      move off 0.12 when the dependents allow it
- [x] Console CI pinned to Python 3.12 (`UV_PYTHON`) after macos-14 moved to 3.14 and
      `fa2-modified` 0.4 has no cp314 wheel (devlog_285); drop the pin once wheels exist
- [x] MCP tools still ignore unknown argument names (`max_depth` for `max_hops` runs the default) —
      refused against each tool's own schema since devlog_225, with a source-scan guard that every
      key a handler reads is declared; console impact `max_hops` aligned to the tool's cap of 20
- [x] Separate workspaces' lockfiles drift while CI is skipped (now caught by `scripts/audit.sh`) — `benchmark/` still listed the local
      crates at 0.1.0 and `tests/integration/` predated the Migrate crates (refreshed here)
- [ ] `missing_docs` enabled in no crate; the largest files (`docs-gen/src/lib.rs` 6k lines,
      `commands/mcp.rs` 4.9k, `fact_ledger.rs` 3.4k) are due for splitting
- [ ] Set `EKOS_CONSOLE_WORKSPACES_ROOT` in any shared console deployment (unset = any path with
      `ekos.toml` is registrable by a write-role user)

## LedgerSMB demo findings (2026-09-28, devlog_226) — found, not yet fixed

14 defects were fixed in devlog_226. These were found in the same run and are still open:

- [x] `resolve` stops on cross-language homonyms (Table `gl` vs PerlPackage `LedgerSMB::GL`, JS vs
      Perl `initialize` — 15 on LedgerSMB). Fixed by RFC 0147 amendment (b), cross-namespace
      narrowing: LedgerSMB with `sql/` + `lib/` + `UI/` observed, 16 → 0 conflicts (devlog_241)
- [ ] Compile `sql/changes/` `ALTER`s on top of the base DDL (RFC 0146 follow-up). A table a
      change file re-creates (`user_preference`, `sql/changes/1.9`) is today two same-id objects
      in the CKM (`SEM002`), the later path winning — deterministic since devlog_242, not modelled. EKOS's repository
      view of LedgerSMB is the pre-upgrade schema: 316 drift findings, e.g. `acc_trans.amount` vs
      `amount_bc`.
- [x] `DQ.UNIQ.001` fires BLOCK on foreign-key columns (`acc_trans.trans_id`, `chart_id`, …) —
      RFC 0175: skipped for a column on the referencing side of a **declared** FK. An inferred FK is
      a candidate, so it does not suppress the rule.
- [x] *(RFC 0175: `Source` nodes keep their alias; each key side goes to the table its qualifier
      names, and a side that cannot be attributed drops the observation)*
      Join-harvest alias resolution attributes columns to the wrong table
      (`country.country_id → entity.id`); measurement prevents a false claim, but the candidates are
      noise.
- [ ] Transform dispositions: a BLOCK like `COMPAT.CH.INFINITE_TIMESTAMP` (`tax.validto`) has no
      place to record "map infinity → NULL", and `load` is `SELECT *`. RFC 0161 follow-up.
- [ ] Canonical rule for `jsonb` (skipped from V3 today, named in the output).
- [ ] P1 profile could be read from the recorded profile facts instead of re-sampled inside
      `review`/`load` — determinism by construction rather than by seed.
- [ ] CLI `--as` is an unauthenticated claim; document that four-eyes needs the console's OIDC path.

## ConflictingEvidence (RFC 0172) — on by default `[conflicts]`

- [x] Phase 1: `ConflictingEvidence` kind, `duplicate_definitions` + `merge_losses` in
      `SemanticCompilerPass` (replaces the silent "later wins" and `SEM002` duplicate-id warnings),
      `ekos conflicts list|show` (devlog_244)
- [x] Phase 2: `label_mismatches` at commit, human-only `ekos conflicts resolve` with carry-forward,
      MCP `ekos_conflicts` + `open_conflicts` on `ekos_state`, counts in `ekos status`
- [x] LedgerSMB: 5 conflicts (1 duplicate definition, 4 labels; 2 labels are misreadings) → 3 after
      the `case_label` fix (devlog_247)
- [x] Phase 3: doc-vs-data findings in `migrate assess` (RFC 0158 `DQ.CONSIST.DOC`), `migrate-dq::doc_claims`, live test `pg-live/tests/live_doc_claims.rs` (devlog_245)
- [x] Doc claims from Markdown/Confluence pages: a sentence naming exactly one `table.column` in code
      formatting is a third documentation source for `migrate assess` (`recovery::column_mentions`,
      verified live, devlog_250)
- [ ] Page claims are matched by table and column name only; a page about another database's table of
      the same name would be read too
- [x] `disputed: true` + conflict ids on `ekos_query`/`ekos_retrieve` claims about a disputed attribute,
      one `RSN008` per disputed entity in the answer (RFC 0173, devlog_248)
- [x] The same marker in `ekos ask`: only a disputed claim's line and an entity note change, so every
      other prompt is byte-identical (a test pins it) and no eval run was needed (devlog_249)
- [x] A label conflict is also linked to its column's table (`conflicts::column_links`), so a question
      about the table surfaces it (devlog_249)
- [x] Console Conflicts tab (list, claims, pick / both valid, write role) + graph ring on objects with an
      open conflict (RFC 0174, devlog_249)
- [x] `ekos eval run` passes the dispute lookup, like `ekos ask` (devlog_251)
- [x] The `case_label` source misread a CASE that rewrites a code (`'A'`→`'L'`) as a label — a
      branch labels a code only when it tests that column alone and the CASE does not map the
      column back into its own codes (`predicates/3`, devlog_247)

## Source freshness (RFC 0171) — on by default `[freshness]`

- [x] Per-file manifest recorded by `ekos build` (same walk, unchanged fingerprint hash), promoted
      by a successful `ekos commit` (devlog_243)
- [x] `ekos freshness` (changed/added/removed files + the objects citing them), `ekos status` /
      `doctor` line, `FRESH001` at compile/commit, MCP `ekos_status` block + note on read results
- [ ] Remote sources (GitHub, Confluence, ClickHouse): only files under `[observe] paths` are compared
- [x] Opt-in `[freshness] content-hash = true`: a content hash per file at build, compared only for
      same-size files whose time moved, so `touch` stops counting as a change (devlog_251)

## Business semantics → LinkML (RFC 0170) — experimental, opt-in `[semantics]`

Source plan: "EKOS × LinkML: Recovering the Semantic Layer from Technical Traces". EKOS feeds
LinkML; generation stays in LinkML.

### Phase 0 — prerequisites · **done (RFC 0135 Parts B/C)**
- [x] Provenance per object (`source_artifact_ids`, `ekos ledger audit`) and deterministic ids

### Phase 1 — MVP on LedgerSMB · **done (devlog_234)**
- [x] Predicate extractor (`recovery/src/sql_predicates.rs`): column-vs-literal predicates in
      WHERE/HAVING/JOIN ON/CASE/CHECK, normalized (`IN`/`OR`/flipped/`NOT`), alias-resolved, lines;
      routine parameters/variables filtered
- [x] Enum usage + meaning sources: column-comment legends, lookup seed rows via FK (and a lookup
      table's own key), CASE labels; CHECK `IN` domains
- [x] Constraint extractor: CHECK (column + table level), NOT NULL / PK / UNIQUE on columns
- [x] Concept synthesis (`semantic/src/business_semantics.rs`): view-defined + recurring filters,
      key columns excluded, names from code labels where known
- [x] Gap report (`ekos semantics gaps`), rationale linker (`git blame -w`, behind a trait)
- [x] `ekos semantics list|show|gaps|eval`, `ekos export linkml` (validates: 0 `linkml-lint` errors)
- [x] First eval run on a *starter* gold set (concept recall 0.73, label accuracy 0.95)
- [ ] **Expert-written gold set** (20–30 accounting concepts, written before looking at output) and
      published numbers, misses included — the starter set is not one. Tooling ready:
      `ekos semantics gold-template` (structure only) + `meta.written_before_seeing_output`

### Phase 2 — review loop · **done (devlog_235, console devlog_236)**
- [x] `ekos semantics confirm|reject|edit` — human-only, never reachable from MCP (source-scan test)
- [x] Status lifecycle: signature over assertion + evidence (lines excluded); `needs_review` on
      change; reviewed items whose traces vanish flagged stale, not dropped
- [x] `ConceptConflict` — threshold (same column/direction, different literal) and name collisions
- [x] Review-based eval metrics: definition precision, gap usefulness
- [x] Console review UI (RFC 0127 web console, devlog_236): review queue, gaps & conflicts,
      LinkML viewer + YAML editor
- [x] Console: bulk confirm/reject (all or nothing) and a side-by-side diff of the edited YAML
      against the current export — devlog_237
- [ ] Re-baseline the starter gold set's `IS FALSE` vs `IS NOT TRUE` predicates — or better, replace
      it with an expert's set

### Phase 3 — wider sources · **done (devlog_238)**
- [x] Pentaho `FilterRows` conditions (structured XML) on the upstream table
- [x] dbt tests: `not_null`/`unique`/`accepted_values`/`relationships`, column descriptions
- [x] PL/pgSQL `IF`/`WHILE`/`EXIT WHEN` on `NEW.`/`OLD.` → the trigger's table
- [x] Standalone analyst `SELECT`s as carriers (views/routines not double-counted)
- [x] Constrained LLM definition text (opt-in): cite-or-drop, hedges dropped, code meanings as evidence
- [x] Exact seed-row lines
- [x] Glossaries (local docs + Confluence), Perl application constants, dbt model SQL (Jinja) —
      devlog_239
- [x] Python `Enum` constants; SQL in Perl strings; filters through CTEs/derived tables and dbt
      model column lineage (demo 6 → 20 of 20 sites) — devlog_240

### Phase 4 — round-trip and agents · **done (devlog_236/237/239)**
- [x] `ekos import linkml` (expert YAML edits → review decisions; matched by `ekos_id`, all or
      nothing, `--dry-run`) — devlog_236
- [x] MCP `ekos_semantics_lookup` / `ekos_semantics_gaps`, status on every answer — devlog_237
- [x] Ontology mapping suggestions from a user vocabulary (annotations only) — devlog_239
- [x] End-to-end demo: `demo/ledgersmb-linkml/run.sh` — LedgerSMB → review → LinkML, checked by
      `linkml-lint`/`gen-*`/`linkml-validate` (devlog_242)
- [x] Compile read knowledge artifacts in timestamp-hashed id order — a table defined in two files
      kept the definition read last, so counts changed between runs (46/47 concepts on identical
      input). Now source-path order (devlog_242)

## Silent wrong results and DDL fallback (RFC 0175, 0176) — devlog_252, 2026-10-11

- [x] EKL property fields and an `unknown field` error
- [x] Join keys attributed by their own qualifier; `Source` nodes keep their alias
- [x] `DQ.UNIQ.001` skips the referencing side of a declared foreign key
- [x] Treasury explorer reads paged by block window
- [x] Per-statement fallback for structural DDL, `SQL005`, a `SQL001` that says why, foreign keys
      from `ALTER TABLE`
- [x] `ekos eval run --agent ollama` under a cloud `[llm]` config asked Ollama for the cloud
      model's name; a switched provider now drops the configured model and base URL
- [x] `sql_transform_analyzer`'s statement splitter was `split(';')` (wrong inside
      dollar-quoted bodies): now a quote-, dollar-quote- and comment-aware `split_sql_statements` (2026-11-07)
- [ ] EKL property filters are applied after a full scan; push them down if a large ledger needs it
- [x] `ekos eval run` prints `Status: PASS` when every scenario errored (seen with a missing local
      model): an errored scenario should fail the run *(RFC 0177, devlog_254)*
- [ ] Rebuild the EKOS self-workspace (its ledger is from 2026-09-23 and has no source manifest)
      before the next comparable eval; a Zen run is metered and needs a go-ahead
      *(still open after RFC 0177: `recover` and `commit` call the configured model for SQL
      analysis, document semantics and `[llm-description]`, so the rebuild itself is metered here)*

## Eval follow-up: retrieval, refusals, uncited answers (RFC 0177) — devlog_254, 2026-10-11

- [x] A symbol's doc comment, signature and fields are indexed for search
- [x] The search index records a content version and is rebuilt when it differs
- [x] The partial-match band is ordered by BM25 rank fused with coverage rank
- [x] A search hit's claim shows the window of its text that matched
- [x] A symbol's source text falls back to its evidence fragment (the artifact lookup found
      nothing on a real ledger: 0 of 101 scenarios)
- [x] Dependents of `M::self` include dependents of every `M::…` import-path object
- [x] A file is found by its name without directory or extension
- [x] `Premise not supported.` as a fixed opening, accepted by the grader
- [x] Refusals counted apart from uncited answers; a run with an errored scenario fails
- [x] `ekos eval run --evidence-only`; question echoes left out of search and counted
- [x] Recall@10 counts an expected name found when any object bearing it is ranked
- [x] Rust struct and enum symbols record `fields` (pass `v5`; needs a recover to appear)
- [ ] A generic file's text past its first ~900 characters is not in the ledger (`code-004`:
      `edition = "2024"` is on line 69 of `ekos/Cargo.toml`). Either record the workspace edition
      as a `Crate` fact in `crate_topology_analyzer`, or section long non-Markdown files
- [ ] A symbol records a knowledge-artifact id (`ka:…`), never the observation artifact holding
      its file, so source text beyond the 40-line evidence fragment cannot be shown. Record the
      observation artifact id on the symbol at recover
- [ ] A documentation section that describes a symbol outranks the symbol (`arch-007`,
      `arch-017`, `code-009`, `code-013`, `lin-009` pass on the section; Recall@10 misses the
      symbol). Candidate: the symbols a top-ranked section references become a retrieval signal
- [ ] `fields` for Python, Elixir and JavaScript types
- [ ] A read-only command only warns about an index built under an older content version;
      `ekos doctor` should report it too
- [ ] A dependents claim about an object without evidence (a `Crate`) shows no evidence id, so an
      answer built from such claims has nothing valid to cite (`dep-001`, AI002). Carry the
      relationship's own evidence, or the manifest's
- [x] `Premise not supported.` was used on one real question (`arch-015`), and two correct denials
      used neither fixed opening (`adv-001`, `sec-003`). Prompt v5 + ruler v7 (devlog_255):
      refusal scenarios 20/20, suite 98/101 on `deepseek-v4.1-flash`
- [ ] `arch-015` asks which ledger primitive the simulation crate stays separate from; the
      sources say it is separate from the compiler pipeline and writes to the ledger. The model
      rejects the premise. Reword the scenario (a dataset edit is a ruler version)
- [ ] `lin-004` expects the word "location"; a correct answer said "span". Add the alternate
- [ ] Full local `llama3` run on prompt v5 (stopped for memory on 2026-10-12; the 20 refusal
      scenarios were 13 → 18 on the wording before the yes/no sentence)
- [ ] `ekos eval run` writes its report only at the end, so a stopped run keeps nothing. Write
      each scenario's result as it completes
- [x] Sonar findings of the 2026-09-29 scan (devlog_256): 57 of 58 functions over the
      cognitive-complexity limit refactored, redundant closures replaced, `Graph.tsx` split;
      `scripts/cognitive-complexity.sh` checks the limit without a scan
- [ ] `semantic::business_semantics::synthesize` is still over the limit (estimated 241 against
      30). It needs a designed decomposition: its phases share borrowed maps and its output order
      is tested
- [x] SonarCloud scan confirms devlog_256: gate passed on `7d321e2`, 0 bugs, 5 smells (devlog_257)
- [ ] Remaining Sonar smells (devlog_257): two functions in `web/ui/src/pages/line-diff.ts` over
      the complexity limit; an undeclared 409 in `web/api/app/routes/semantics.py`; a missing
      `ASC` in `migrate-logic/tests/clickhouse_semantics.sql`
- [x] `ledger/src/search.rs::query_scored_marked` added the memory-path boost clause twice; RFC 0101 describes one, duplicate removed (2026-11-07)
- [x] (fixed 2026-11-07: warns only when the prompt is ≥95% of the window) `ollama.rs::likely_truncated` was `prompt + num_predict >= num_ctx`, which is true on every
      call when `[ai] max-tokens` equals the context window. Warn only when the prompt itself
      nears the window
- [ ] A devlog that names an adversarial scenario's invented entity is not a verbatim question
      echo and stays searchable (`adv-001`)

## Production deployment (plan of 2026-10-13)

- [x] RFC 0178 Part 1 — EKOS home and projects: `ekos project add|list|show|remove`, global
      `--project` / `--tenant` / `--home`, state under `<home>/data/<tenant>/<project>/state`,
      sources never written to (devlog_258)
- [x] RFC 0178 Part 2 — named sources for local directories and repositories: `[[sources]]`,
      `source` / `sources` on `File` and compiled objects, `ekos source add|list|remove`,
      `project add --source <name>=<dir>`, `build --source` (devlog_259)
- [ ] RFC 0178 Part 2 remainder: `confluence` / `github` as source kinds; `source` on rollups,
      business-semantics items, label conflicts and LLM descriptions; `Person` attribution; a
      `--source` flag on `query find` / `ask` and a `source` argument on MCP tools
- [x] RFC 0179 — installer into `$EKOS_HOME/bin`, production Docker image (binary + console API
      + built UI), `deploy/docker-compose.yml`, console creates and runs home projects, console
      state under `$EKOS_HOME/control`, `image` job in `release.yml` (devlog_260)
- [x] Offline install package for Linux x86_64 (`scripts/package-release.sh`: glibc + static
      musl from the committed tree, `SHA256SUMS`, `install.sh`, `INSTALL.md`, a test install);
      install instructions in README, deployment guide (image offline via `docker save`/`load`)
      and capabilities page (devlog_267)
- [x] RFC 0184 — console settings in `console.toml` editable by an owner, secrets in the OS
      keychain, local single-user mode, Windows environment for child processes (devlog_268)
- [x] RFC 0185 — installer: `ekos setup` browser wizard and `--answers`, `ekos console`
      launcher, `ekos uninstall`, full packages with a bundled Python, `install.ps1`, release
      `package` job (devlog_269)
- [x] v1.1.0 released 2026-10-14 (tag on 89faa70): full packages for Linux x86_64/aarch64,
      macOS arm64, Windows; the release `package` job and the `web-os` CI rows green (devlog_273)
- [ ] RFC 0185 remainder: the packages built and the console's tests pass on Windows and macOS
      runners, but no person has installed one there; `install.ps1` never run (no pwsh here);
      login services activated only by tests' fakes (systemd/launchd/schtasks never enabled for
      real); no code signing
- [x] RFC 0186 — every command from the web (`ekos commands --json`, classes, Commands tab,
      validated argv) and every setting (`ekos config schema --json`, Settings form) (devlog_270)
- [ ] RFC 0186 remainder: lists of tables (`[[sources]]`, `[migrate.connections.*]`) stay in the
      text editor; extension-build commands are not in the catalogue
- [x] RFC 0187 — chat with a configured model using the project's EKOS tools (Chat tab,
      providers over HTTP, read-only tools under the person's scope, metered switch, setup step)
      (devlog_271)
- [x] RFC 0188 — uninstall in the browser: `ekos uninstall --ui` (page served by the binary,
      plan + projects + typed confirmation), Settings → Uninstall EKOS in local mode
      (`--detach`, `systemd-run --user` under the login service) (devlog_272)
- [x] RFC 0189 — Init & compile button: one chained run init → … → commit → coverage, stage
      arguments as data on the command (devlog_272)
- [ ] RFC 0188 remainder: the Windows path (delayed removal of `bin\` while the page runs) and
      the macOS launchd path not run on those systems; no uninstall from a team server's console
- [ ] `ekos console stop` ends a pipeline run in progress: it waits 20 s, then force-ends the
      console, and the run's `ekos` stage carries on orphaned while the console records the run as
      lost (hit upgrading a real install to v1.1.0 during an Init & compile). It should refuse,
      or wait, while runs are active, and say which.
- [ ] `install.ps1` moving a locked `bin\`/`console\` aside (and refusing when EKOS runs) has
      not been run on Windows.
- [x] Chained runs' stages get `run_stage_timeout_seconds` (6 h) instead of 30 min; `install.sh`
      replaces a running binary (devlog_273)
- [ ] Intel macOS full package: `cryptography` 50+ has no x86_64 macOS wheels, so the release
      builds the command only for Intel Macs. Revisit if wheels return, or pin per platform
- [ ] RFC 0187 remainder: answers arrive whole per step (no token streaming); Anthropic and
      OpenAI providers checked only against recorded request/response shapes — no paid call was
      made; per-tenant chat models
- [ ] RFC 0184 remainder: the console's test suite passes on Windows and macOS runners
      (`web-os`, green since 89faa70; still `continue-on-error` — make it gating); the real
      keychain was only detected here, not written to
- [ ] Install package remainder: aarch64 Linux and macOS packages (the script builds on Linux
      x86_64 only); the image is not in the package
- [ ] RFC 0179 remainder: `ekos eval run` writes reports under the source root (fails on a
      read-only source; the console's Evals tab is empty for a project); arm64 image; the image
      job has not run on GitHub yet (first run is the next tag or a manual dispatch)
- [x] RFC 0180 — console: tenants, users (OIDC), groups, roles (viewer / reviewer / operator /
      admin) per tenant or project, API tokens (viewer / operator only), per-tenant audit log
      and source roots, one `authorize` function + route-walk test, versioned schema migration,
      production mode, Admin page (devlog_261)
- [ ] RFC 0180 remainder: deleting a tenant or a user; an endpoint for audit records with no
      tenant (platform actions, sign-ins); token rate limiting; the image has not been rebuilt
      and run with RFC 0180; a real OIDC provider has not been exercised end to end (tests sign
      the session cookie themselves)
- [x] RFC 0181 — read scope: allow / deny by source, path pattern or object, enforced in a
      store wrapper (`ekos_ledger::scope::ScopedStore`); `--read-scope`; per-call scope over
      MCP; scoped / refused tool lists; console rule bindings and scoped routes; leak suite
      with mutation checks (devlog_262)
- [ ] RFC 0181 remainder: `source` on derived objects (rollups, semantics, conflicts) so a
      restricted reader can see the ones derived only from what they see; a restricted
      reader's dashboard, semantics and conflicts; `--read-scope` on `ekos ask` and
      `docs generate`; `ekos_transformation_*` not yet checked against a scope (refused);
      rules by object kind; the leak suite has no edge between two sources (the pipeline
      links nothing across them in the fixture)
- [x] RFC 0182 — MCP gateway on the console (`POST /mcp/<tenant>/<project>`): role-filtered
      tools, caller's scope on every call, audit of every call; servers on demand with idle
      shutdown and a cap (devlog_263)
- [ ] RFC 0182 remainder: OAuth for MCP clients; rate limits per token; not yet exercised with
      a real MCP client (VS Code, Claude Desktop) — tests speak the protocol over HTTP; a call
      longer than the idle time on a server at the cap can be cut by eviction
- [x] RFC 0183 — `ekos home backup` / `restore`; per-tenant model credentials by variable name
      and the metered switch; `docs/deployment.md` (devlog_264). **The production plan of
      2026-10-13 (RFC 0178–0183) is complete.**
- [ ] RFC 0183 remainder: scheduled and encrypted backups; a write lock for SQLite-backed and
      partitioned stores during backup; per-tenant spending limits; restore across EKOS
      versions is untested
- [x] End-to-end check of the plan (devlog_265): `deploy/e2e/run.sh` runs the image built from
      the committed tree with a real OIDC provider (Dex), two tenants, roles, a limited viewer,
      tokens, the gateway, backup and restore into a new volume: 108 checks. Fixed from it:
      sign-in answered 500 when the provider was unreachable, the sign-in was cancelled or the
      state was stale; the session cookie was never `Secure`; the guide's restore steps failed
      on a new volume
- [x] Second pass (devlog_266), 143 checks: a group whose members come from the provider's
      claim; the MCP project's Python client against the gateway (protocol 2025-11-25); every
      console page in headless Chromium for an admin, a limited viewer and a stranger. Fixed
      from it: `/w/<tenant>.<project>` was a 404 on a direct load; no way to ask a provider
      for the `groups` scope (`EKOS_CONSOLE_OIDC_SCOPES`); a limited viewer's graph page made
      requests it is refused
- [ ] Still not verified: VS Code, Claude Desktop or ChatGPT as the MCP client (none can be
      driven from here; ChatGPT also needs a public URL and OAuth, which is not built); a
      provider other than Dex; the `image` job on GitHub; the pages by eye — the browser check
      looks for text, script errors and failed requests, not layout
- [ ] Moving an in-place `./.ekos` workspace into the home is a manual copy; no command does it
- [ ] The cluster compile worker ships a config between processes and loses `location`

## EKOS Lakehouse (RFC 0190) — PostgreSQL → Iceberg pipelines, separate public repo

Plan of 2026-10-16. The product lives in `alexeyban/ekos-lakehouse` (public, MIT) as an
extension; this repo gets only what reads and understands (RFC 0190 "Where each part lives").

### M0 — stack and dialect
- [x] RFC 0190 (the design) and RFC 0191 (extension seam v2) (devlog_274)
- [x] Seam v2: extension commands with catalogue classes, `main_with_args`, scoped extension
      MCP tools; refuses a taken name or an unclassified leaf (devlog_274)
- [x] `Lakehouse*` rows in `custom_kinds::REGISTRY` (devlog_274)
- [x] `plugins/sql-dialect-trino`; the dbt analyzer falls back to it (devlog_274)
- [x] `Dialect::Trino` in `migrate-validate`, SQL snapshot pinned (devlog_274)
- [x] `classify_with` (statement classifier under another grammar); serde on drift shapes
- [x] Live three-engine agreement (PostgreSQL / Trino / Rust): 31/31 canonical forms, hashes,
      prefixes and bucket checksums on Trino 483 (ekos-lakehouse devlog_2)
- [x] Lakehouse repo bootstrap: workspace, `ekos-lakehouse` binary, `lakehouse doctor`
- [x] `deploy/docker-compose.lakehouse.yml`: PostgreSQL, Trino, Polaris, **SeaweedFS** (MinIO's
      community edition is unmaintained and ships no images), Dagster
- [x] Trino client + read-only `TrinoReader` (every statement classified before sending)
- [x] Throughput measured: 10 M rows at 0.46–0.57 M rows/s single statement, 0.79–0.91 M with 4
      key ranges — Trino stays the load path
- [x] Exit: a planted one-row defect between PostgreSQL and Iceberg caught by V3 (V1 unchanged)
- [ ] Not yet: the Lakehouse repo on GitHub (public) and EKOS `main` pushed, so it builds without
      a sibling checkout; the guarded executor for writes (M1)

### M1 — bronze (RFC 0192) · **done 2026-10-16** (ekos-lakehouse devlog_3)
- [x] Type map from PostgreSQL's catalog, checked against the connector (which silently drops
      columns under default settings); lossiness classes; a refused column refuses its table
- [x] Load mode from facts: full, or incremental only when a declared watermark is proven by a
      BEFORE UPDATE trigger; key-set diff tombstones
- [x] Generated SQL + `lakehouse.lock.json` + Dagster project; Iceberg maintenance scheduled
- [x] `lakehouse reconcile` (V1–V3 + planted control) and `run-report` as ledger facts
- [x] Exit: Pagila on a 5-minute schedule, 16/16 green, control firing, twice in a row
- [ ] `lakehouse doctor` checks the source catalog's two connector settings
- [ ] Bronze partitioning from profile facts

### M2 — silver (RFC 0193) · **done 2026-10-17** (ekos-lakehouse devlog_4)
- [x] dbt-trino silver generated from source facts: dedup to bronze's current state, approved
      masks only, tests from keys / NOT NULL / foreign keys / enum labels, docs from comments,
      YAML snapshots for declared history
- [x] `lakehouse check`: lineage through the compiled ledger, test and doc coverage, drift
      (generation manifest), sqlfluff lint — each a ledger fact
- [x] Dagster: silver assets after bronze, dbt tests as asset checks
- [x] Exit: Pagila (131/131, lineage 107/107) and LedgerSMB (167 models, lineage 1193/1193,
      lint 169/169) green
- [ ] M2b: inferred keys (RFC 0158), RFC 0158 DQ rules as tests, confirmed RFC 0170 concepts
      as docs, a passthrough read for ±infinity columns instead of refusing the table

### M3 — source schema changes (RFC 0194) · **done 2026-10-17** (ekos-lakehouse devlog_5)
- [x] Live-vs-deployed diff by OID / attnum; nine classes; policy per class
- [x] Safe classes committed (incremental tables get idempotent `schema.sql`); others proposed
      on EKOS-owned branches with impact from the compiled ledger; paused / pending state
- [x] Exit: all nine classes driven by real DDL on the sandbox, each with its action; every
      proposal merged, rebuilt proposals merge cleanly, loads reconciled green
- [ ] GitHub pull requests (`git-remote` + `gh`): built, not exercised — needs a real repository
- [ ] Dagster code-location reload after a new table is added; V5 for routine changes

### M4 — gold from descriptions (RFC 0195) · **done 2026-10-17** (ekos-lakehouse devlog_6)
- [x] Description format (Markdown + YAML header); terms resolve against silver or are asked back
- [x] Compiled where the header says enough (many-to-one joins only); prose drafted by local
      Ollama with a reflect-and-retry loop; anti-invention (`check_candidate_with`, new in
      `migrate-logic`) plus `EXPLAIN` on Trino for every draft
- [x] Grain and reconciliation tests; proposal branches; approval by merge
- [x] Exit: three LedgerSMB marts — one asked back (`region`) then resolved, two with model
      drafts; 0 invented atoms; dbt build 12/12; lint clean
- [ ] Confirmed RFC 0170 concepts as a resolution source (none are confirmed in the sandbox);
      Confluence intake; metered providers (with consent)

### M5 — monitoring and self-serve (RFC 0196) · **done 2026-10-17** (ekos-lakehouse devlog_7)
- [x] Health per table and layer from ledger facts (schema state and dbt results now recorded)
- [x] `status`, `alert` (webhook, transitions once), `metrics` (OTLP → collector → Prometheus)
- [x] MCP `ekos_pipeline_status` / `ekos_table_health` (scoped, read-only)
- [x] Deep `doctor`: connector exposes every column, read-only role, Iceberg, gold model
- [x] Quickstart, runbook, troubleshooting; the quickstart executed verbatim by
      `deploy/e2e/quickstart.sh` — fresh database to 4/4 healthy (**RFC 0190 v1 exit**)
- [ ] Console Lakehouse tab (needs console extension pages in core — its own RFC)
- [ ] Before a public release: GitHub repo + PR path exercised, EKOS `main` pushed and pinned by
      tag, a release binary instead of "build from source" in the quickstart
- [ ] `Target::Iceberg` (migrate-dq) and any engine variant in `migrate::connection` — added
      with the M1 type map, when there are rules for them
- [x] M1 type map: an unconstrained PostgreSQL `numeric` arrives in Trino as `number`, which
      Iceberg rejects — measured precision/scale gives `decimal(38,s)`, otherwise refused

## RFC 0197 — LLM task routing, cost accounting, model bake-off (2026-10-17, devlog_276)

- [x] Phase 1: `[llm.tasks.<task>]` routes + fallbacks, one selector (`ekos_recovery::route`),
      `provider = "zen"` on Messages / Responses / Chat Completions, Anthropic model + base URL,
      temperature retry, usage log, prices, `budget-usd`, data policy, `ekos llm routes|usage|probe`
- [x] Bake-off ($0.73): `ask` Haiku 5.5 98/101; `doc-semantics` Luna / Haiku / GLM-5.3 Flash 40/40
- [x] Doc-semantics: route `max-tokens` + `DOCSEM006`; newest artifact per document only
- [x] `ask` for the rest (2026-10-17): MiniMax M3 99/101 ($0.17), GLM-5.3 Flash 95, Qwen3.8 Flash
      92 (19 s median), GPT-5.4 Nano 87 (5% hallucination); total bake-off spend $1.08
- [ ] Measure `description` (the ~6,000-call regeneration) on a sample before switching it
- [ ] `ekos llm bench` (replay a task's real prompts) — the bake-off ran the passes by hand
- [x] `ekos.toml` + `ekos.zen.toml` on the measured routes: Haiku 5.5 default, MiniMax M3 for `ask`, GPT-6 Luna for `doc-semantics` (4096)
- [ ] Lakehouse gold drafter adopts the router (its own repository)
- [ ] Mistral Large 4: refuses `reasoning_effort` and `temperature` silently; per-model request quirks

## RFC 0198 / 0199 — console extension pages, Lakehouse tab and installer (2026-10-17, devlog_277)

- [x] RFC 0198: `EkosExtension::console_pages`, `ekos extensions --json` (checked against the
      catalogue), console `GET /api/extensions` + panel route, generic `ExtensionPage`
- [x] RFC 0199 (core part): `setup` under the running binary's name, `package-full.sh` for an
      extension binary, `ConnectionRef::secret_file`
- [x] Lakehouse: the tab, `lakehouse tables|proposals`, `install.sh` + `lakehouse install`,
      docs; verified from a package in a scratch home (sample and an external database)
- [x] Published: EKOS pushed, ekos-lakehouse on EKOS `main` by git, release v0.1.0 (2026-10-17)
- [x] One Dagster for every project: a Dagster workspace, one code location per project, asset
      keys prefixed by project (ekos-lakehouse devlog_10)
- [x] Console: a home project created while it runs appears on the next project list
- [x] `ekos-lakehouse --version` names itself (`EkosExtension::binary`)
- [ ] macOS/Windows packages for Lakehouse (the stack is only tested on Linux)


## RFC 0200–0205, 0207 — Pentaho packages to lakehouse dbt; console pages v3 (2026-10-18, devlog_279)

- [x] RFC 0200 seams: `Pentaho*` registry rows, `Task::Translate`, `JavaDecompiler` extension hook
- [x] Redaction: Kettle `Encrypted <hex>` passwords and XML password elements (pipeline logic v4)
- [x] RFC 0201–0205 (in ekos-lakehouse): deep Kettle model, typed expressions + relational IR,
      code steps (JavaScript / Java class, symbolic execution), medallion split + dbt output,
      model drafts with anti-invention checks
- [x] RFC 0207: console page selections, code / graph / markdown views, bound actions; metered
      `/cli` runs need the tenant's permission; the lakehouse Pentaho tab
- [x] RFC 0204 §M6: written up for the community (lakehouse `docs/pentaho-verify.md`, issue
      template, X post draft) — no PDI run here (devlog_280)
- [x] RFC 0206 (private ekos-binary): JVM statement recovery behind `JavaDecompiler` — pdfbox
      93.8% Statements; compiled Kettle plugins translate end to end (devlog_280)
- [x] RFC 0205 model bake-off: ran 2026-10-18 ($0.37): Haiku 5.5 11/15 ground truth → default
      `[llm.tasks.translate]`, Luna fallback; found + fixed JS null arithmetic (devlog_281)
- [ ] Normaliser / Denormaliser, Data validator, Combination lookup, Delete; job entries beyond TRANS
- [x] Push EKOS + lakehouse; switch the lakehouse `[patch]` back to git `main` and re-lock
- [x] `ekos marketing post` (RFC 0030 amendment); Pentaho verification call posted on X;
      ekos.dev Lakehouse guides (devlog_281)

## External review: issues #10–#20 (VerEKOS, 2026-10-19, devlog_283)

- [x] #18 #19 #20 redaction: `read_redacted` for every source re-reader; `git blame` summaries
      redacted; excluded paths refused (RFC 0043 amendment)
- [x] #10 content-derived evidence ids (RFC 0135 E1)
- [x] #12 evidence on compiled edges + rollups (RFC 0135 E2)
- [x] #17 walks skip unconfirmed-claim endpoints; dependents carry status (RFC 0135 E3)
- [x] #11 deterministic ClickHouse audit event; MCP ledger writers pinned by a test (RFC 0056 amendment)
- [x] #16 review decisions cite reviewer/note evidence; `AuthorizedBy` is human-only —
      `ekos treasury confirm|reject` (Review class), refused by `ekos_identity_review`
- [x] #15 RFC 0007 amendment
- [x] #13 `KnowledgeReader` / `KnowledgeStore` split; Runtime + graph export read-only by type (RFC 0135 E4)
- [x] #14 review guard resolves imports/aliases/globs/macros; rename check (RFC 0149 amendment)
- [x] Global evidence check at the commit boundary (`evidence_everywhere.rs`) + the 5 gaps it found (devlog_284)
- [x] Writer allowlist test parses `mcp.rs` with syn (devlog_284)
- [ ] `EkosExtension::call_mcp_tool` to take `&dyn KnowledgeReader` (breaks both extension repos —
      do together)
- [ ] `build.rs` test `rebuilding_after_a_ledger_clear…` is flaky under load (`remove_dir_all`
      DirectoryNotEmpty — a background writer still has the ledger dir open)

## Oracle / iDempiere: static analysis for legacy estates + lakehouse operator workflow (plan v3, RFCs 0209–0218)

Testbed: iDempiere `release-13` @ `3355eb5fc9`. Order: Part 0 testbed → Part I core analyzers (no DB first) →
Part II console workflow steps 1–3 (demo-grade) → seam + steps 4–7 → Part III deletes → Part IV CDC (opt-in).

### Part 0 — testbed
- [x] iDempiere source pinned (`release-13`), code census measured (devlog_286)
- [x] Oracle XE 21c compose profile (`docker-compose.oracle.yml`) + iDempiere 12 seed import
      (`deploy/fixtures/idempiere-oracle.sh`), `ekos_ro` read-only user, census committed
      (`evals/oracle-idempiere/part0/`) (devlog_288)
- [x] ~~Full (non-slim) XE image for time-zone file v26~~ — measured: the full image has the same single file
      (v35); `TEST`/`AD_SCHEDULER` rows stay absent in the testbed (devlog_289)
- [ ] PostgreSQL twin (parity + fallback demo source); row census

### Part I — EKOS core, deterministic
- [x] RFC 0209 Phase 1 — Java observer + declaration parser, `JavaType`/`JavaMethod` (devlog_286)
- [x] RFC 0209 Phase 2 — application model recognizer, `ModelTable` (devlog_286)
- [x] RFC 0209 Phase 3 — embedded SQL harvester, `ReadsFrom`/`WritesTo` to `ModelTable` (devlog_286)
- [x] RFC 0209 Phase 4 — ticket anchors in Java comments (devlog_286)
- [ ] RFC 0209 follow-ups: `ModelTable` business names into RFC 0170 synthesis; config list of ticket keys;
      reduce the 219 unparsed embedded statements (clause-sized placeholders)
- [x] RFC 0210 Phase 1 — `oracle` dialect (17 line-preserving rewrites), `dialect` on `Table`, conflicts within
      one dialect, `init --detect` engine-directory rules; Oracle migration statements rejected 5,317 → 9 (devlog_287)
- [x] RFC 0210 Phase 2 — `crates/plsql` + `Flavor::PlSql` + `PlSqlAnalyzerPass`; `db/oracle` 60/61 routines
      complete, 991/992 statements (devlog_287)
- [x] RFC 0210 Phase 3 — schema history: 2,154 change sets, 26,060 changes, 0 unrecognized; commit links (devlog_287)
- [ ] RFC 0210 follow-ups: measure view parsing in Oracle files (the view pass reads raw text, which keeps
      `(+)`/`FORCE`); ~~link the 17,171 changes to dump-only tables via RFC 0211's catalog~~ (done,
      17,171 → 3, devlog_288); PL/SQL lowering into the Transformation IR (with RFC 0164); `db/oracle` ↔ `db/postgresql`
      twin diff; replayed per-table schema from the change sets (input to RFC 0211)
- [x] RFC 0211 Phase 1 — `crates/ora-live`: guarded read-only sessions, write probe, `DBA_*` catalog
      reconciled exactly with the census (devlog_288)
- [x] RFC 0211 Phase 2 — `[[databases]]`, Oracle observer, `OracleCatalogPass`; schema changes linked
      11,748 → 28,916 of 31,620 (devlog_288)
- [x] RFC 0211 Phase 3 — code ↔ database conflicts with explanations (pending migration by time + release
      horizon, translation tables); 444 conflicts, 239 explained, 173/173 checked against
      `AD_MigrationScript` (devlog_288)
- [x] RFC 0211 Phase 4 — profiles P0–P2 (`[[databases]] profile`), log-state facts, marker-row gate; 116
      mandatory-but-nullable → 11 hold nulls / 105 none, all re-counted (devlog_289)
- [x] Live sources outside the build fingerprint; superseding pass output at compile; dropped catalog objects
      leave the model (devlog_289)
- [ ] `supersedes_earlier_runs` for other whole-answer multi-input passes (`dependency_analyzer`?) — measure the
      accumulation first
- [ ] RFC 0211 follow-ups: `change_not_applied` (opt-in `AD_MigrationScript` read, decision D3); compare the
      37 ambiguous routine names; `ekos doctor` names a missing Instant Client
- [x] RFC 0212 — write behaviour per table: update class (144 tables skip `Updated`), delete classes (users
      754, cascade 298, app 107, purged 12), change log; `PO` delete receivers; opt-in `AD_Table` dictionary
      flags (devlog_290)
- [ ] RFC 0212 follow-ups: the 63 unresolved `PO` delete receivers (fields, return types); the dictionary read
      for `AD_MigrationScript` (`change_not_applied`, RFC 0211)
- [x] I.8 git ticket links — RFC 0219: `[tickets] keys` (detected from file names), `Ticket` objects from commits,
      `TicketFor` to change sets and Java code; `[observe] git-max-commits`; 4,597 tickets on 16,260 commits (devlog_291)
- [ ] I.8 docs repository and wiki snapshot — RFC 0221 Phases 1–2 built: Markdown front matter → `Document`
      properties (iDempiere docs: 3,016 → 2,520 sections, 499 descriptions), section `tickets` + `TicketFor`
      (860 sections cite a ticket), `scripts/wiki-snapshot.py` (Special:Export XML or API; stops on a block).
      Phase 3 (code + docs project): 1,743 sections linked to tickets; schema → ticket → docs page chains (devlog_293).
      Open: a real wiki export (wiki.idempiere.org answers scripts with
      a Cloudflare challenge — needs a browser Special:Export) and its licence; neither source is licensed for
      republishing (docs repo has no licence file)
- [x] I.9 structured run logs — RFC 0220: pipeline commands write JSON lines (`EKOS_RUN_LOG` or `.ekos/runs/`),
      model calls counted (0 on iDempiere), warnings capped; console events route + Steps table (devlog_292)
- [ ] RFC 0220 follow-ups: run logs for extension commands (Part II steps); the 24 non-UTF-8 historic iDempiere
      migration scripts `recover` skips unread (decode Latin-1?); redaction pattern for `sk-ant-…` keys; check the
      Steps table in a browser on a live run
- [x] Part I exit: 25-question eval with expected citations, without and with the database — RFC 0222, dataset
      `evals/idempiere/` (`idempiere-25`): evidence shown for 9/18 in both projects; Claude Haiku 5.5 answers pass
      14/25 (with DB) and 15/25 (without), 0% hallucination, all 6 adversarial declined; the database adds nothing
      measurable yet (devlog_294)
- [ ] RFC 0222 follow-ups: code over docs prose in ranking when a question names a table/class (idc-002/003/005/006);
      excerpt window reaching the matched line (idc-004); `WriteBehaviour` and live profiles reachable by search
      (idb-001..003); `table.column` → its `SchemaChange` (ids-001); a citation check/retry in `ask` (4 correct
      answers uncited)

### Parts II–V (ekos-lakehouse, console) — not started
- [x] RFC 0213 Phase 1 — review subjects (scope, pii, conflicts, identity, write-behaviour, glossary), item decisions,
      digest-bound sign-off; `ekos review` / `ekos signoff`; iDempiere: a schema change made the `pii` sign-off stale
      naming the new column (devlog_295)
- [x] RFC 0213 Phase 2 — `ekos workflow status` step bar, `EkosExtension::workflow_steps()`, `ekos_signoff_status` MCP
      tool, `workflow::require_signoff` gate, cached review summary (24.5 s → 1.8 s); ekos-lakehouse reports steps 2,
      4–7 and with `require-signoff = true` refuses `generate`/`sync`/`gold draft` (devlog_296, lakehouse devlog_13)
- [x] RFC 0213 Phase 3 — console step bar + Review page (decisions, typed sign-off, digest), `ekos review identity`,
      full item cache refreshed by every review write; browser walk-through on iDempiere 18/18 (devlog_297)
- [x] RFC 0223 — `ekos database add|list|test|remove`, console Sources tab, source credentials in the keychain
      (`Tenant.source_env`, independent of metered calls), `LD_LIBRARY_PATH`/`TNS_ADMIN`/`ORACLE_HOME` in the base
      environment; browser run from an empty project: census = compiled for every kind (devlog_299)
- [x] RFC 0224 — identity candidates must agree word for word; `identity/current.json`; iDempiere 25 → 1 (devlog_299)
- [x] Console: Init & compile ends with `workflow status` (review cached); Conflicts list 300 s limit; Review table
      no longer overflows
- [ ] RFC 0213 follow-ups: 195 open conflicts still block a full iDempiere sign-off (a person's work); add the Review and
      Sources pages to `deploy/e2e/s8_browser.py`
- [x] RFC 0214 Phase 1 — `ekos docs generate --layout estate`: 1,060 iDempiere pages (areas, tables, glossary,
      DocAction index, routines, history, findings) from the ledger, scope from the review, no values, licence gate;
      GitHub wiki dry run 1,061 files / 0 broken links (devlog_298)
- [x] RFC 0214 demo published (maintainer's request, 2026-10-25): public repository
      https://github.com/alexeyban/ekos-lakehouse-oracle — the 1,060 generated pages (`docs/estate`), a step-by-step
      walkthrough of steps 1–3, testbed, project config, run logs, review state, eval summary; GPL-2.0
- [ ] RFC 0214 EKOS wiki publish (github.com/alexeyban/EKOS/wiki) — not done; the demo repository took its place
      unless the maintainer still wants it (`--prefix iDempiere --sidebar keep`)
- [ ] RFC 0214 Phase 2 — `lakehouse docs generate --scope source|pipeline` / `lakehouse docs publish`, the console's
      Documentation page and step 2 on the bar; which statuses each DocAction method sets; routine flowcharts;
      Confluence / Azure DevOps runs (dry-run only without sandbox credentials)
- [ ] RFC 0215 requirements → marts
- [x] RFC 0216 — lakehouse `Source` trait (Pagila pipeline byte-identical), Oracle source over `[[databases]]`, Oracle →
      Iceberg type map, `Dialect::Oracle` + `UnitPlan::digest_columns`; iDempiere 901/903 tables planned, 12 loaded and
      reconciled green with the control; fixed: decimal reconciliation could agree over rounding (Oracle), Trino row SQL
      overflowed the read guard's stack on wide tables (devlog_300, lakehouse devlog_14)
- [ ] RFC 0216 follow-ups: a Dagster run of the whole `ADEMPIERE` pipeline; silver over Oracle names (step 6); the same
      no-rounding guard for PostgreSQL's decimal rule; `lakehouse install --source` for Oracle; LedgerSMB gate (its
      database is gone from the sandbox)
- [x] RFC 0225 — step 5 behind the scenes: application watermark from write-behaviour facts (iDempiere 739/901
      incremental), delete plans by class, `lakehouse deletes` (bucketed key diff, mass-delete guard, tombstones,
      retained purges), Dagster step; live single/re-insert/mass/purge green; a home project's pipeline no longer lands
      in its sources (devlog_301, lakehouse devlog_15)
- [x] RFC 0226 — step 5 UI: step 3's signed decisions in the plan (scope, PII masks, write-behaviour overrides), the
      proposal in the state dir, `lakehouse extraction show|change|approve`, the plan digest + `LakehouseApproval`
      fact, `require-plan-approval` gate in `generate`, step 5 on the bar, the console's Extraction page; EKOS
      `Action::inputs` (typed text on page actions). iDempiere 849 planned / 53 out of scope / 1 mask; browser 11/11
      (devlog_302, lakehouse devlog_16)
- [x] RFC 0227 — step 6: Oracle check lists + application-model code facts into the plan; silver flags → boolean,
      declared lists (error) / code lists + code references (warn), retained-purge flag, snapshot hard deletes;
      `lakehouse run`; Oracle `CHAR(n)` padding kept (Trino's cast dropped it); Dagster/dbt-safe names; a 165-table subset run in Dagster: bronze green, silver built, 3,664/3,667 tests pass, 3 data warnings; fixes from the run: reload on a changed load expression, no `$` in Iceberg names, YAML 1.1 booleans, numeric value lists, the lock always rewritten
      (devlog_303, lakehouse devlog_17)
- [x] ~~RFC 0227 the full 849-table iDempiere run in Dagster~~ — dropped (2026-10-26, maintainer's decision); the
      165-table subset run stands as the step 6 evidence
- [x] RFC 0215 — step 4: `lakehouse requirements draft|edit|show|approve` + the console's Requirements page;
      `Task::Requirements` (EKOS); a draft from text by the routed model over a catalogue excerpt, resolved by EKOS
      (case-insensitive names, `via` join choice, ≤ 4-key paths, one path per table, similar-name candidates);
      approval commits `marts/<mart>.md` + `LakehouseApproval` `mart:<name>`; `gold draft` gated by
      require-plan-approval; step 4 on the bar. iDempiere: hand-written spec → gold; llama3 draft → 9 edits →
      approved → gold, nothing invented; browser 14/14 (devlog_304, lakehouse devlog_18)
- [x] RFC 0228 — step 7: `lakehouse marts show|propose|merge|build|reconcile` + the Marts page; `run --asset` with a
      code-location reload; merge = `LakehouseApproval` `gold:<mart>`; reconciliation totals as `mart_reconcile`
      metrics; step 7 on the bar. iDempiere: 4 marts approved → reconciled, every total equal; browser 8/8
      (devlog_305, lakehouse devlog_19)
- [ ] RFC 0228 follow-ups: Build waits on the page (it returns once launched); generated Dagster schedules default to
      running — an install-time choice; marts not described by a requirement
- [ ] RFC 0215 follow-ups: relative dates in a requirement (`last two years`); a draft from text attributed to the
      signed-in person (class *external* gets no reviewer); several marts from one request
- [ ] RFC 0225–0227 follow-ups: a found delete that contradicts the code as an EKOS conflict; cascade + real purge
      routine planted on the testbed; a filter on the Extraction page's table list; PostgreSQL `char(n)` rule text says
      the padding is kept, but both sides' casts drop it (consistent, so reconciliation is green); the console showing
      dbt test results per table; business names/descriptions from the application model in silver docs (licences)
- [x] RFC 0229 zstd advisories (RUSTSEC-2026-0391/0403/0410): zstd 0.14.3, parquet 60, tantivy 0.27 (devlog_307);
      the extensions' lockfiles follow
- [x] Plan exit report against VI.4's gates (`evals/oracle-idempiere/exit/`, devlog_308): 8 met, 2 partial, 2 BLOCKERS
- [ ] Exit BLOCKER (deferred by the maintainer 2026-10-26, solve later): 195 code ↔ database conflicts (and 1 identity
      match) to settle in step 3 — a person's work
- [ ] Exit BLOCKER (deferred by the maintainer 2026-10-26, solve later): plant a cascade delete, a keyless table and a
      permissions loss on the testbed and check each is handled as designed (RFC 0225, plan III.5)
- [x] Exit: run logs for steps 3 and 6 on the testbed — `idemsales` (devlog_310): sign-offs, conflict decisions and
      identity in `<state>/runs/`, the load as a console run
- [x] RFC 0230 step 2 in the console (devlog_309): `lakehouse docs show|generate|publish`, `[extensions.lakehouse.docs]`,
      the Documentation page; published to github.com/alexeyban/ekos-lakehouse-oracle/wiki (with the demo book)
- [x] Demo repository ekos-lakehouse-oracle: the full result (submodules at the exact commits, the generated pipeline,
      containers, guide, results, book, presentation, wiki) — 734eccd
- [ ] RFC 0217 optional CDC
- [x] RFC 0218 generated demo book (devlog_306): run logs for every write/review/admin/external command, lakehouse
      stage lines, step 2 from `<state>/docs/estate.json`, ekos-lakehouse `tools/demo-book` (tour + render + PDF), the
      iDempiere book in the demo repo `book/`
- [ ] RFC 0218 follow-ups: the review page runs `review`/`signoff` outside the run queue, so their logs land in
      `<state>/runs/` (the book finds them there) rather than on a console run page;
      ~~a step-6 run from the console on the testbed~~ done on `idemsales` (devlog_310)
- [x] RFC 0231 each lakehouse project's own silver and gold schemas (`silver_<tag><schema>`, `gold_<tag>`), and
      lakehouse-docs column lineage for upper-case Oracle names (devlog_310, lakehouse devlog_22)
- [x] End-to-end video demo: new project `idemsales` (iDempiere order-to-invoice slice, 33 tables), steps 1–7 from the
      console, 3 marts reconciled; narrated MP4 + screenshots + diagrams + runbook in the demo repo `video/` (devlog_310)
- [ ] Workflow order: step 4 needs the deployed plan (`requirements draft`: "no deployed plan"), so steps 5 and
      generate must come first, but the bar offers step 4 next. Either the bar orders 5 before 4, or requirements
      resolve against the approved plan before generate (found recording the video, devlog_310)
- [ ] Dashboard growth chart: `ekos ledger timeline --json --bucket day` exceeds the console's 20 s on a 676k-entry
      ledger (`idemsales`); precompute at commit or cache by ledger count
- [ ] Silver accepted-values warnings on iDempiere: `C_DOCTYPE.DOCBASETYPE` and `C_PAYMENT.TRXTYPE` hold codes the
      application's code list does not declare — settle in step 3 (glossary) or widen the generated test
- [ ] Column lineage: a `count(*)` measure has no upstream column, so a mart's count shows no path to the source

## RFC 0233 — cross-reference integrity check (2026-10-30, devlog_311)

- [x] Phase 0: `ekos_semantic::xref` (diagnostic model, name normalization, fingerprints without ids or lines),
      `[xref]` in `ekos.toml`, `<state>/xref-ignore.toml` with a mandatory `reason`, the integrity index
      `<state>/integrity/current.json` written at `ekos commit`
- [x] Phase 1: `UnresolvedReference` / `AmbiguousReference` from routine/view footprints, Kettle and SQL
      transformation steps, Java embedded SQL and dbt sources; `ekos check refs` with `--scope`, `--min-confidence`,
      `--format table|json|sarif`, `--fail-on`, `--baseline <time|report.json>`, `--show-suppressed`
- [x] Phase 1 precision on LedgerSMB: 2 errors in 1,366 references, both real (devlog_311)
- [x] iDempiere code + scripts without the database: 597 errors / 1,349 warnings → 0 / 0 (609 info, hand-checked)
      after the redefinition, model-claim, migration-history and test-code rules (devlog_311)
- [ ] Phase 1 precision on the iDempiere testbed **with the live Oracle catalog** (the devlog_311 run had code and
      scripts only)
- [x] Phase 2 (devlog_312): SQL routine calls + per-dialect built-ins, Perl / Elixir / JS-relative / Python
      imports (excluded directories → coverage gaps), `ReferenceCycle`, `OrphanArtifact`, the `ReachabilityRules`
      contract + registry guard
- [x] Phase 3 (devlog_312): SQL routine reachability (`UnreachableSymbol` / `DynamicReferenceUnknown`), per-family
      metrics with the dynamic share, `ekos_xref_check` MCP tool (scope-refused), `--from-index`
- [x] Phase 4 (devlog_312): console Integrity tab + dashboard tiles, estate-docs *Reference integrity* section
      (ekos-lakehouse inherits it), `ekos check explain` cite-or-drop triage (`Task::Triage`)
- [ ] Config ↔ code: no extractor records environment-variable or config-key reads yet
- [ ] Reachability for Rust (record visibility, `main`, `#[test]`; cross-file calls), Python (`__main__`,
      `pyproject` entry points, a call graph), JS (`package.json` `main`/`exports`), Java (a call graph; `@Test`;
      dictionary entry points) — each family is declared unsupported in `xref_reach::RULES` until then
- [ ] Perl / Python code's SQL is not extracted: their table reads count neither as uses (orphans) nor as routine
      callers (reachability is dynamic wherever such code exists)
- [ ] Oracle `CREATE TYPE` is not compiled (constructor calls are warnings)
- [ ] ekos-lakehouse: bump its EKOS dependency so `lakehouse docs generate` carries the integrity section
- [ ] iDempiere AD checks (`AD_Column.Callout`, `AD_Process.Classname`, …) need the dictionary rows: extend
      `[[databases]] dictionary` (RFC 0212) beyond `AD_Table`

## RFC 0235 — PostgreSQL and ClickHouse as project databases (2026-11-01, devlog_317)

- [x] `[[databases]] kind = "postgres" | "clickhouse"`, `ekos database add --kind`, per-kind connect check
- [x] `ekos-plugin-postgres` (pg-live read-only session, reconciled) and `ekos-plugin-clickhouse::catalog` (`readonly=1`), both with a write probe
- [x] One analyzer for all three dialects (`CatalogDialect`; Oracle ids unchanged), `PostgresCatalog` / `ClickHouseCatalog` kinds
- [x] Console Sources tab: Kind selector, per-kind hints, Oracle-only fields hidden; API validates per kind
- [x] `database test` counts compiled objects from the latest model (a dropped object no longer reads as a difference)
- [x] Integrity check: ClickHouse built-ins; live objects choose built-ins by their `dialect`
- [ ] Profiles (`p1`/`p2`) for PostgreSQL and ClickHouse (pg-live has P0/P1 profiling already)
- [ ] MySQL, SQL Server, Snowflake as `[[databases]]` kinds (each needs a read-only live reader first)
## RFC 0232 — EKOS on Azure, Google Cloud and AWS (2026-10-30, devlog_313)

- [x] `ekos home backup --to <url>` / `ekos home restore --from <url>`: S3, Azure Blob, GCS (`object-storage` feature, in the image; GCS added to `object_store`)
- [x] Console instance lease (single writer over a shared home) and scheduled backups (`backup_url`, `backup_cron`)
- [x] `ekos-git-sync` (sources from git, token as a header only) and `ekos-entrypoint` (secret files → variables) in the image
- [x] Terraform: `deploy/terraform/modules/{common,azure,gcp,aws}` × `vm | container | kubernetes`, examples per cloud
- [x] Helm chart `deploy/helm/ekos` (one replica, Recreate, CSI secrets, git-sync sidecar)
- [x] CI `deploy` job: terraform fmt + validate, helm lint + template, script tests
- [x] Azure `vm` applied for real through Azure Pipelines, demoed and destroyed (2026-10-31, devlog_315; private repo inbox0216/ekos-deploy)
- [x] Azure `container` (Container Apps) applied, demoed: rollout lease ping-pong, file names in `ignore-patterns` read by recover, 504 on a slow MCP answer, `logs_destination` — all fixed (2026-11-01, devlog_316)
- [ ] Apply the rest: Azure kubernetes, Google Cloud, AWS
- [ ] Ledger commit on a network disk is write-latency-bound (48 min for 142k objects on an Azure disk, unchanged from P4 to P20; ~100 ms per object on Azure Files NFS, 3½ h for 142k): batch or group-commit the fact writes
- [x] Restore from the newest backup on first start over an empty home (2026-10-31, devlog_314; a failed read stops the start)
- [x] `exposure = public | private` for the console's address: internal Container Apps environment + private DNS, Cloud Run internal ingress, internal ALB on ECS and EKS, `gce-internal` on GKE (devlog_314)
- [ ] Private endpoints for the secret stores and backup buckets (needs Terraform run from inside the network)
- [x] Kubernetes ingress presets: GKE managed certificate on a reserved address, EKS Auto Mode ALB with `certificate_arn` (devlog_314)
- [ ] AKS ingress preset — once azurerm can enable app routing's Gateway API (its NGINX ends Nov 2026)
- [x] `terraform test` with mocked providers for every module (25 runs, in CI); platform start-probe limits fixed (Container Apps, Cloud Run) and pinned
- [x] Release smoke test checks git sync, entrypoint and `object-storage` in the image; `.dockerignore` fix
- [x] Monthly cost table per cloud × compute in `docs/deployment.md` §10
- [x] Pin the image to the latest release (1.1.0) instead of `:latest` in the modules, examples and chart (2026-10-31)
- [ ] Release an image containing RFC 0232 and move the pin to it (1.1.0 has no entrypoint, git sync, `backup --to` or lease)

## RFC 0240 / 0241 — Benchmark adapters, BIRD Mini-Dev, Text-to-SQL quality (2026-11-04, devlog_318)

- [x] `ekos eval bench list|prepare|run|compare|export`; bench runs listed by `ekos eval history`
- [x] BIRD adapter, Mini-Dev 1024 SQLite suite (pinned archives), fixed-seed 40/60 tune/hold split, `--sample N`
- [x] Leakage guards tested: archive + project allowlist, scan of sources and every ledger (clean on 1,349 texts)
- [x] EX / Soft-F1 / R-VES mirroring the official scorer; SQLite math functions registered; bootstrap + McNemar `compare`
- [x] Export `bird-submission` (prediction file in question order + metadata sheet)
- [x] Cells A–D, C′ on a 100-question hold-out sample: Zen Haiku 5.5 and local qwen2.5-coder:3b
- [x] RFC 0241: column profiles, value lookup v2, ekos-v1 prompt + result checks, failure categories, billed vs cached tokens
- [x] Final hold-out (302 q): G 63.9% vs A-4k 53.3%, +10.6 [+4.3, +16.9]; spend $1.67 of $2
- [x] Official-scorer parity: 704 predictions, identical EX verdicts; 1 SQLite-version difference (parser stack, 3.37 vs 3.46), reported apart (2026-11-04)
- [x] formula_1 is worse under the pack (55 vs 79): profile reported NULLs but not `''` (7 of 9 losses) — profile v2 + cell G2 (RFC 0241 §6)
- [x] G2 measured: tune 67.7 (formula_1 10→16/22); hold 66.9 vs A-4k 53.3 (+13.6), run after the analysis (RFC 0241 §6)
- [x] SQL analyzer: `COMMENT ON` missed tables/columns declared with quoted identifiers (every BIRD description was dropped) — fixed, `SqlAnalyzerPass` v6; `ekos eval bench context`
- [ ] Measure a cell with the dictionary descriptions (needs budget; projects rebuild on the new EKOS version)
- [ ] Few-shot examples from `bird23-train-filtered` (new suite, train split only)
- [ ] `bird-dev` and the cleaned `bird-sql-dev-1106` suites; the PostgreSQL variant of Mini-Dev (exercises RFC 0235)
- [ ] Ollama provider: honour `[llm] base-url` (it reads only `OLLAMA_BASE_URL`)

## RFC 0242 / 0243 — Text-to-SQL agent; per-dialect SQL checking and generation (2026-11-05, devlog_319)

- [x] `ekos-sqlgen`: schema model, scope-resolving analysis, lint L001–L011 + E001, probes E000/P001–P005, tool-using agent with verify
- [x] SQLite dialect plugin; facts + generation notes for every dialect (registry test)
- [x] BIRD cells G3/G3-full, J (loop), K (agent), K2 (agent + verify); `ekos eval bench checks` replay; profile v3 sentinels
- [x] Results: K2 tune 75.8 vs G3 68.7 (+7.1, p=0.007); hold 76.2 vs 71.5 (+4.6, CI [0, +9.3], p=0.06); vs raw DDL +22.9; spend $2.13 of $3
- [x] Live read-only probes in the postgres (role write check), clickhouse (readonly=1) and oracle (read-only txn) plugins; single-SELECT guard
- [x] `ekos sql check --database/--sqlite`, `ekos sql generate`, MCP `ekos_sql_check` (static; dialect notes), `text-to-sql` skill
- [ ] dbt-regeneration benchmark (RFC 0242 §2.4): needs a dbt project with seeds or a fixture database
- [ ] Live probes for MySQL / SQL Server / Snowflake / Databricks (no live plugin yet)
- [ ] A fresh text-to-SQL test set: Mini-Dev's hold-out was inspected on 2026-11-05
- [x] Model screen (10 q) + Sonnet vs Haiku on 100 tune q: 87.0 vs 78.0 (+9, CI [+1, +17], McNemar p=0.064), Sonnet ~20× cost (devlog_320)
- [ ] Haiku → Sonnet escalation on findings (cheaper than all-Sonnet), measured on the same 100 questions
- [x] SonarCloud in CI (`.github/workflows/sonar.yml`): every push to main + weekly; quality gate enforced; fix-after-push rule in CLAUDE.md

## RFC 0244 — BIRD-Test submission (2026-11-05, devlog_321)

- [x] bird-dev suite (New Dev), predict-only questions, checkpoint/--resume, profile deadlines
- [x] Dev: EKOS K2 + Haiku 5.5 + evidence = 65.84% EX (1,534 q), $2.82 billed
- [x] v1.3.0 released; public repo alexeyban/ekos-text2sql-bird, Docker run tested end to end
- [x] The user sent the submission email to bird.bench23@gmail.com (2026-11-07) (no key in it); BIRD runs the test set
- [ ] Next lever: `wrong_columns` (11% of dev answers): extra identifying columns

## RFC 0245 — Apache Ossie interchange (2026-11-07, devlog_322)

- [x] `ekos-ossie` crate: spec 0.2.0.dev0 types, 0.1.1 reader, SQL → DataType, builder from the ledger, structural checks; vendored official schema (apache/ossie@8437d59)
- [x] `ekos export ossie` (status filter, `--database`/`--source`, YAML/JSON); composite `primary_key` / `unique_keys` recorded on tables (DDL + live)
- [x] Ingest: `OssieAnalyzerPass` at recover, `ossie_links` at commit (dataset → table, Ossie-vs-schema conflicts), `ossie/current.json` so deleted files drop out, EKOS's own exports skipped, synonyms indexed (search content v3)
- [x] `ekos import ossie` (human-only review round trip); MCP `ekos_ossie_export` (scoped); console Semantics → Apache Ossie view
- [x] Official `validate.py` passes on exports (opt-in test `EKOS_OSSIE_REPO`)
- [x] Public validation: `scripts/ossie-validate.sh` + `ossie.yml` (pinned + upstream main) and `tests/ossie_e2e.rs` on the TPC-DS fixture — export, ingest + re-export, review round trip, planted conflicts (devlog_323)
- [ ] Carry ingested *model-scoped* metrics (they reference Ossie dataset names, not EKOS's)
- [ ] Ossie ontology + mapping documents (`ontology/`), BusinessConcept ↔ Ossie concept
- [x] Ingested metrics in the text-to-SQL agent's context (`sqlgen`) — RFC 0246 (devlog_324)
- [ ] Propose `EKOS` for Ossie's `extensions/vendors.md` upstream (the user's call)
- [ ] Re-pin the vendored schema when Ossie releases 0.2.0

## RFC 0246 — Putting ingested Apache Ossie models to work (2026-11-07, devlog_324)

- [x] `ekos_ossie::knowledge`: one resolver — metrics over tables (AST walk), joins, keys, synonyms, time axes; skipped with reasons
- [x] Text-to-SQL: synonyms, unique keys, declared joins, time axes, `metric` tool + prompt block, L002 keys, L012 metric shape
- [x] `ekos export dbt-semantic`: MetricFlow semantic models + simple/ratio metrics, key tests, skipped.md
- [x] Business semantics: Ossie legends as code meanings (source `ossie`), metric descriptions as glossary
- [x] Ask/query: synonym and metric-name resolution with `via`
- [x] EKOS Migrate: Ossie keys as uniqueness claims; tier V2m metric reconciliation (live PG→ClickHouse, planted control)
- [ ] `dbt parse` with MetricFlow on the exported layer (opt-in, needs dbt-metricflow)
- [ ] V2m for multi-table metrics (needs the join on both engines)
- [ ] Time dimensions reached through a join (MetricFlow requires one on the measure's own model)

## Public demo: questions → SQL → dashboards on Azure (2026-11-07, devlog_325)

Plan: `ekos-demo-public/docs/PLAN.md` (private repo `alexeyban/ekos-demo-public`).

- [x] Private repo `ekos-demo-public`: Terraform (EKOS `modules/azure` console + ADLS Gen2 + PostgreSQL), demo question set, draft public rules
- [x] Phase 1 applied on "Azure subscription 1", North Europe (West Europe refuses new resources there); console healthy; ingress limited to `allowed_cidrs`
- [x] EKOS Azure module: Container Apps ingress honours `allowed_cidrs`; outputs `container_app_environment_id`, `subnet_id`, `identity.id`
- [x] M0 RFCs written: 0247 annotations, 0248 questions → dashboards (triage, gold changes), 0249 safety, bans, limits (status Proposed)
- [ ] M0 remainder: accept the three RFCs; the 15–20 question set against the real gold marts
- [x] M1 slices 1-3 (RFC 0247, 2026-11-07): `semantic/src/annotations.rs` (record, closed rule vocabulary, staleness, applicability), `ekos annotate add|list|show|withdraw|approve|confirm`, read-only MCP `ekos_annotations`; e2e `crates/cli/tests/annotate_e2e.rs`
- [x] M1 slice 4 (RFC 0247, 2026-11-07): `ekos annotate resolve --rule` (dry run by default; `semantic/src/bulk_resolve.rs`: rationale + a matcher required, `pick_source` only when exactly one claim fits, capped), the pure annotation module moved to `ekos-kir` so `runtime`/`docs-gen` can read it; consumers: approved synonyms resolve a business word in `understand`, generated pages carry "Notes from people" (escaped, stale marked, no page per annotation)
- [x] M1 console (RFC 0247, 2026-11-07): `web/api` `routes/annotations.py` + `annotations_write.py` (list = read; add/withdraw = operate; approve/confirm = review; a person's text sits after `--`), a Notes tab (`pages/Annotations.tsx`) and a "Notes from people" section on the graph's object panel (`ObjectNotes.tsx`; skipped for a restricted reader and for time travel). A stale annotation is listed by default because it is the one that needs a person.
- [ ] M1 remainder (RFC 0247): the Review page does not yet offer `annotate resolve` (CLI only: it takes a rule file); `annotations::applicable` rules (default filter, units, fiscal year) are consumed by RFC 0248's term resolution, which does not exist yet
- [ ] M2 close step 3 on iDempiere (195 conflicts + 1 identity open; real per-kind decisions, a person's work)
- [x] M3 slice 1 (RFC 0248, ekos-lakehouse 1ec8caf, 2026-11-07): `lakehouse gold ask <request.json>` — terms-only request (no field can carry SQL), triage into possible_now / possible_with_addition / possible_with_change / needs_clarification / impossible against the plan and `marts/*.md`, compiled SQL + anti-invention verdict; read-only, no model call
- [ ] M3 remainder (RFC 0248): the model call (question → terms), gold-change proposals and their hard gates (tests, reconcile, size/time limits), the AI review as an EKOS query, daily limit + consent, the build queue, Superset publishing + chart reconcile, console step-8 page; applying `annotations::applicable` rules in term resolution
- [ ] M4 remainder: sign-in (Entra ID/Google/GitHub), OpenCode Zen with limits, GitHub App, ACA Job for dbt; publish Iceberg files and enable phase 2 (`enable_lakehouse`, Polaris/Trino/Superset config unverified)
- [x] M5 moderation backend (RFC 0249, 2026-11-08): `web/api` `moderation_policy.py` / `moderation.py` / `moderation_model.py` / `routes/demo_safety.py`; deterministic signals decide alone, a model (OpenCode Zen, Haiku 5.5, ~540 tokens a message) only for what they miss and only fails closed; bans, 24 h blocks, daily limits, address rate and block, owner log + unban; 135 tests; live red team 0 false positives (RFC 0249 §6)
- [x] RFC 0250 (2026-11-08, devlog_329): `ekos_sql_generate` MCP tool (EKOS's BIRD agent, opt-in, metered rule, daily cap 50) + console gateway per-person 5 / per-token 50 + Superset fork uses it (per-user 5/day, instance 50/day); Superset Ask (AI) grounded on EKOS MCP (ekos-superset 0647aa1)
- [x] RFC 0250 amendment 1 (2026-11-09, devlog_330): `ekos_sql_generate` `tables` — the caller's allow-list narrows the agent's schema (v1.4.4)
- [ ] Persist the built SQL schema / Ossie model in the project's state, so a console restart does not rebuild them for minutes (devlog_330; the Azure demo hides it with a warm job)
- [ ] Polaris (lakehouse on Azure): fixed token-signing key so a restart does not invalidate clients' tokens; re-run bronze for the 44 failed tables when the lakehouse is switched back on (devlog_330)
- [ ] Azure public demo (devlog_329): compile the iDempiere PG project for the console (local `idemsales` ledger empty, its `ekos.toml` rejected: `profile`/`dictionary` are Oracle-only); enable `[sql-generate]` + `superset_ekos_project` on Azure; ACA sign-in (GitHub/Google) for console read-only + Superset user role; lakehouse phase 2 (Polaris/Trino, Iceberg from PG); ekos.dev entry points; route dashboard charts through `ekos_sql_generate`
- [ ] M5 remainder (RFC 0249): consent screen and the modifying-change flow (RFC 0248 §2.3); a human red team, multilingual and multi-turn attacks; the rules page numbers; spending `additive`/`modifying` from the gold-change flow; archiving inactive dashboards
- [ ] **BLOCKER before launch (RFC 0249 §3.1): OpenCode's Terms say "own internal use, and not on behalf of or for the benefit of any third party"** — get written confirmation from OpenCode (help@anoma.ly) or serve the demo through another provider (own Anthropic account, Azure OpenAI, local model); also disclose the 30-day retention of Claude requests on Zen
- [ ] M6 console step 8, M7 recorded demo + ekos.dev page
- [ ] Before launch: OpenCode Zen terms (third-party use of the owner's key) and `[llm]` endpoint support; data-protection/erasure design (see Ongoing: retention RFC)
- [ ] Static console tokens are the only sign-in on the deployed console today (IP allow-list is the protection)


## RFC 0252 / 0253 / 0254 — Profiling for understanding, people as a source, the analyst loop (2026-11-10, devlog_331)

- [x] RFC 0252 §3.1: profiles (P0/P1/P2) for Oracle, PostgreSQL, ClickHouse through one shared planner
- [x] RFC 0252 §3.2: literal coverage, first/last seen and dead codes, implications, candidate keys
      (`GrainCandidate`), history and soft-delete patterns — `ekos profile run|show`
- [x] RFC 0252 §3.3–3.4: data-seeded references (in-database MinHash, LSH, inclusion), cross-database
      `value_overlap` on `SameAs` — `ekos relationships discover|list`
- [x] RFC 0252 §3.5: SQL Server (live-verified) and Informix (live-verified over DRDA) live sources
- [x] RFC 0252 §3.6–3.7: `relationships` review subject; MCP `ekos_profile`, `ekos_relationships`
- [x] RFC 0252: new codes (`code_history`, `new`), per-month usage (CLI sparkline, console chart), usage
      evidence (Query Store / dm_exec / syssqltrace / sysptprof / pg_stat_statements / pg_stat_user_tables)
- [ ] RFC 0252: Informix CSDK path live (needs an IBM account)
- [ ] RFC 0252 §8: iDempiere precision measurement (confirmed / proposed) and the BIRD re-run with
      the new signals in the pack
- [x] RFC 0253 Phase 1: images / sheets / slides parsers, the inbox source (files, links), testimony
      (meaning source, `testimony_mismatch`), MCP `ekos_testimony`
- [x] RFC 0253: `[testimony] decides-for` records the review decision (an edit of the label, `review_basis: testimony`)
- [x] RFC 0254 §3.1–3.5: open questions (derive, rank, route, status on read, reveal, export, digest),
      code-vs-data checks, `ekos probe` / `ekos_probe`, `source-explorer` agent
- [x] RFC 0254 §3.6: the source passport on estate table pages
- [ ] RFC 0254: `null_not_handled`, `cast_will_fail`; docx/xlsx questionnaire export; RFC 0228
      expectation hand-off; acceptance on LedgerSMB + iDempiere top-20 judged by an operator
- [x] `ekos resolve` read every knowledge artifact ever written (510 instead of 248 after a cache-key
      change): it now reads the same selection as `compile` (current outputs, newest per target)
- [ ] RFC 0252–0254 QA leftovers: testimony evidence from a probe keeps counts without their code
      labels; `--about` ambiguity lists no ids; `questions show | head` broken pipe; passport shows
      "_unknown_" where the licence gate withheld a meaning; `[questions] owners` take effect only at
      the next derivation; estate pages for a table in two databases show the ClickHouse copy's
      (empty) foreign keys.

## RFC 0255–0258 — source-engine seam, interaction map, transformation chain, dashboard health (2026-11-11/12, devlog_332)
- [x] RFC 0255 phases 1–5: `SourceEngine` an open identifier, `SourceProvider` + `Engines` registry
      (lakehouse), `CanonDialect` / `Dialect::Registered` + conformance kit (`migrate-validate`),
      `SourceCapabilities` recorded at plan and shown in the estate docs, an out-of-tree fixture engine
      and the guide; byte-identical locks and reconciliation SQL measured before/after (849-table lock)
- [x] RFC 0255: every live suite run 2026-11-12 on a private stack — trino 6/6 (planted defect),
      capabilities, bronze (Pagila), changes (m3), oracle_live 5/5 incl. the Oracle conformance kit, the
      fixture engine end to end (bronze + reconcile) 6/6; the Oracle delete test writes only to a named
      scratch schema
- [x] RFC 0256 phases 1–3 and phase 4 EKOS side: matrix, PostgreSQL observed access, findings, role
      review, questions, console Interaction page, MCP `ekos_interaction`
- [x] RFC 0256 phase 4 lakehouse side: extraction-plan writer warnings with advice; decision recorded
      in the RFC 0226 changes (`--keep`); open question 1 decided (ekos-lakehouse ba1ebf6)
- [x] RFC 0256: phase 4 exit browser run (17/17, Playwright on the console); observed access on Oracle
      (`V$SQL`) and ClickHouse (`system.query_log`), "no usage statistics" stated on every surface for
      SQL Server / Informix / a PostgreSQL without `pg_stat_statements`; `first_observed` /
      `calls_since_previous`; role → Kettle job by connection user; Kettle Update/Delete steps are writes;
      `read_only_consumers`; triggers explain no role's write; console Systems graph; `AppProcess` actors
      from the iDempiere dictionary (open question 4); open questions 2–4 decided
- [x] Deleted code no longer counts (2026-11-12): `recover` records each pass's knowledge outputs
      (also for cached passes, in the pass manifest) in `<artifacts>/current-knowledge.json`;
      `compile` and `resolve` read only those; file collectors skip observations of deleted files;
      the interaction map counts only code the latest compile holds
- [ ] Ledger reads (EKL, search, docs, MCP) still return a deleted file's objects: the ledger is
      append-only history. A "current" filter for them is a separate decision (`AS OF` semantics)
- [x] RFC 0256: iDempiere's dictionary on PostgreSQL (`kind = "postgres"` + `dictionary = "idempiere"`):
      identical `AppProcess` objects and table flags; 337/337 equal on a seeded copy of the Oracle seed
- [ ] RFC 0256: verify the PostgreSQL dictionary on the real idemseed-pg (needs a read-only credential)
- [x] Foreign keys between the same two tables no longer merge into one (`dedup_relationships` keys
      them by constraint / `fk_desc`): iDempiere 3,686 declared FKs, BIRD european_football_2 31
- [x] RFC 0257 phases 1–2, EKOS side: `ekos transformation graph|list`, MCP
      `ekos_transformation_graph`, console Transformations tab, notes on a step
- [ ] RFC 0257: the mart side (`lakehouse marts graph`, term → node), phases 3–5
- [x] RFC 0258 phase 3: dashboard health in ekos-lakehouse (`lakehouse dashboards sync|status|publish-health`,
      alert rule, `ekos_dashboard_health`)
- [x] RFC 0248 §2.4: dashboard bundle (`dashboards/<key>.yaml`); the fork's terms mode with
      EKOS-compiled SQL (`ekos_dashboard_compile`) and reconciliation with silver; `sync` reads bundles
- [x] RFC 0258 phases 1, 2, 4, 5: versions, revert, copies on branches, term-level merge and
      conflicts, mart_addition/mart_change through the §2.3 gates, drift and republish, adoption
      (measured on a synthetic testbed, RFC 0258 §9.2)
- [ ] RFC 0248 §2.3 AI review and build queue; the Dagster path for dashboard marts; `needs review`;
      the §2.5 console review screen; the §4 measures
- [x] `scripts/sonar-local.sh`: SonarCloud's gate rules locally on the changed lines (Rust, TS/TSX, Python, shell)
- [x] v1.5.0 released: Windows full package installed and its console started in the Release workflow;
      setup/uninstall hangs on Windows fixed; local chat gets an Ollama context that holds its tools;
      MSIX for the Microsoft Store built as a workflow artifact
- [ ] Microsoft Store submission of the MSIX (Partner Center, by the owner); display name `EKOS.DEV`
      approved by the owner (2026-11-12)
- [x] `ekos.toml` that does not parse is an error naming the file (it silently ran on defaults);
      `config validate`, `doctor`, `init` still run on it; keys nothing reads are warnings
      (`serde_ignored`), also in `config validate` (`unknown-key`)
- [x] RFC 0259 gold marts on DuckDB, EKOS side D1–D5: dialect `duckdb`, dbt-duckdb projects, canonical
      form, read-only probe (`ekos sql check --duckdb`), `[[databases]] kind = "duckdb"` + console Sources
- [x] V2 orders PostgreSQL text `COLLATE "C"` (an `en_US.utf8` source diverged at V2 only)
- [x] Code-vs-database conflicts compare only the application's databases; claim paths name the engine
- [x] RFC 0260 (ekos-lakehouse): X1 downstream impact of a source change (marts, dashboards), X6
      `change_measure`, X7 edit gates on DuckDB, X8 totals before/after, X9 `lakehouse spec`
- [x] RFC 0260 §2.5, the chapter 9 dry-run gaps: L002 through functions/casts, L013 constant under a
      column's name, L014 date function on quoted text (EKOS); unreadable tables refused, stale scope keeps
      the deployed tables, unreviewed new tables held, new tables wait for the plan approval, source-only
      widening, silver impact from model YAML, Dagster reload after generate, additive edits carry the
      approval (ekos-lakehouse); the fork blocks L013
- [x] RFC 0260 X4 `ekos review show <subject> --changed` (+ console `?changed=true`), X5 `lakehouse
      extraction approve --table` (generate builds the approved tables, holds the rest)
- [x] Two proposals merge back to back: no lock hash in `.generated.json`, one silver YAML per model;
      `generate --from-lock` keeps step 3's masks
- [ ] RFC 0260 X10/X11 shown in `spec` / `lakehouse alert` only; console UI for `--changed` and per-table approval
- [x] RFC 0261 D0 spike on Linux (Mint 21.3 / Cinnamon, WebKitGTK 2.50.4): `desktop/` Tauri 2 shell attaches
      to or starts the console and signs in with no sign-in screen; tray, quit dialog, run-end notifications
      (pulled forward from D1); `ekos console open --json` prints `{url, code}` (devlog_335)
- [ ] RFC 0261 D0 on Windows (WebView2 on a clean Windows 10), macOS (WKWebView), and a Linux machine with an
      NVIDIA driver; IPC scoped to the loopback origin (§6.1); a hidden window's `EventSource` (§6.2)
- [x] RFC 0261 D1 (part): the app in the MSI/pkg/deb/rpm and the full packages, built and unit-tested on
      Linux, Windows and macOS by the release workflow; installer tests check it is placed, linked and
      removed; v1.6.0 (devlog_336)
- [x] RFC 0261 D1: `ekos console status --json` (with `set_up` and the runs in progress), `stop --json`,
      `stop` refusing while runs are active (`--wait`, `--force`; uninstall and the MSI force), single
      instance, and a start-up screen that sends a home without `console.toml` to EKOS Setup (devlog_339)
- [x] RFC 0261 §8: EKOS Setup in the app's window; the installers' EKOS Setup entries start
      `ekos-desktop --setup`, falling back to the browser wizard (devlog_340)
- [x] RFC 0261 §9: no browser and no terminal on a desktop install: no EKOS Console entry beside the app,
      uninstall in the window, Windows login start and MSI stop without a window (devlog_340)
- [x] RFC 0261 §10 (D5): the Microsoft Store MSIX holds the full app (EKOS.DEV, EKOS Setup, the console and its
  Python, the `ekos` alias); a startup task `ekos-login.exe` for start at login; agents through the alias; write
  virtualization off. Tested in CI by installing it on a Windows runner (devlog_342)
- [ ] RFC 0261 D5: the Windows App Certification Kit on the MSIX; the startup task at a real login; Store
  certification (submission is the owner's)
- [x] Plain ASCII terminal output on Windows (`ekos::ascii`, devlog_341)
- [ ] RFC 0261 §9 on a real Windows: the login task's start and the MSI's quiet stop seen without a window
- [ ] RFC 0261 D1: the app started on a fresh Windows and macOS by a person (Linux: the setup-first screen and
      single instance seen under Xvfb, devlog_339); notification app name "EKOS.DEV" through the `.desktop` entry
- [x] RFC 0261 U1 + U2 (part of U3): tokens and a per-person light/dark/system theme, the sidebar shell from
      one navigation model (`web/ui/src/nav.ts`), badges, status bar, the command palette (Ctrl/⌘ K), and the
      Workspaces, RunDetail and evidence-panel pages; fonts bundled (devlog_337)
- [x] RFC 0261 U3 page pass: every page on `PageHead` / `QueryView` / `Empty` (`web/ui/src/ui.tsx`), one
      list-and-detail pattern for the Decide pages, one form pattern for Configure, charts and the graph canvas
      following the theme; ~465 lines of unused CSS removed (devlog_338)
- [x] RFC 0261 U1 exit: `deploy/e2e/package.sh` passes against the new shell in Chromium and in WebKit 27.2
      (`E2E_BROWSER=webkit`), every stage including chat with a local model (devlog_338)
- [x] Console: the Graph, Commands, ekos.toml, Settings, Review, Sources and Conflicts pages no longer throw when
      an API answer lacks a list they read; each query fills it in with `select` (devlog_339)

## Talend projects: knowledge path and translation (plan 2026-11-19, RFCs 0262–0268)

Plan: `talend-plugin-plan.md`. Decisions taken as the plan recommends: knowledge path public in EKOS,
translation in the extension (D1); fixtures fetched by commit hash, never vendored (D7); generated Java under
`poms/` skipped (D5).

### Slice 1 — metadata and lineage
- [x] Part 0: fixtures A and B pinned (`scripts/talend-fixtures.sh`), independent census (`scripts/talend-census.py`
      → `evals/talend/census.json`) (2026-11-21, devlog_343)
- [x] Part 0: fixtures C (`KompallyAkhil/Talend2`) and D (`singhSurajsehwag/Talend_SQL`): Studio-written joblets,
      component-framework components, `tJavaRow`, `tJoin`; pinned, censused, no licence file (fetched, never
      vendored) (2026-11-21, devlog_345)
- [x] A fixture with ELT components and several database engines in one project: fixture E
      (`magrcrsdg/POC_DataCloudTalend`); ELT maps read, lowered to the IR and traced (911 lineages, 0 gaps, 85% of
      data components mapped); Studio's `documentations/generated/` no longer read as documents (2026-11-21,
      devlog_346)
- [x] RFC 0262 umbrella, RFC 0263 model, RFC 0264 ledger (2026-11-21)
- [x] `ekos-talend` reader: jobs, components, TABLE parameters, schemas, tMap, links/triggers, contexts,
      connections, schemas, routines, `tRunJob` calls, Java string folding; equals the census on fixture B
      (14 jobs, 272 components, 232 links, 58/58/442 tMap) (2026-11-21)
- [x] Redaction of Talend secrets (`PIPELINE_LOGIC_VERSION` 7); 0 encrypted strings in fixture B's `.ekos/`
- [x] `talend` observer and `TalendAnalyzerPass`: 8 keyed kinds, `Calls`/`RowLink`/`Triggers`/`UsesConnection`/
      `UsesContext`/`UsesRoutine`, IR per job with `column_refs`; fixture B end to end through commit (2026-11-21)
- [x] RFC 0264 Phase 2: column lineage across components (tMap with variables and joins, aggregate, hash,
      tJavaRow, filters) and across jobs through tables: one `TalendColumnLineage` per target column with steps,
      origins, gaps and a formula, `ColumnFeeds` between jobs and `upstream` back to the first sources; fixture B
      368 lineages, 0 gaps, `FAIT_VENTE.NB_MT_VENTE = sum(ODS_VENTE.QTE_VENTE*ODS_VENTE.PRIX_VENTE)` (2026-11-21,
      devlog_344)
- [x] Joblets: `joblets/**` read (`TalendJoblet`, its components, `UsesJoblet`) and inlined into each job's IR and
      lineage (`Project::expand`); synthetic tests only (2026-11-21, devlog_344)
- [x] Joblets checked against Studio-written joblets (fixtures C, D): the `xmi:XMI` envelope, links named after
      ports (kind by line style), triggers through trigger ports, a two-port joblet's second port; no use names
      `PROCESS_TYPE_VERSION` (2026-11-21, devlog_345)
- [x] `ekos check refs`: `NameIndex` compares names as `data_lineage::name_key` does (fixture B 53 errors → 0,
      LedgerSMB unchanged), Talend steps are extractor `talend`, and the report is stable from run to run
      (2026-11-21, devlog_345)
- [x] Lineage through `tBufferOutput` into the calling job (`tRunJob` with rows), and through file outputs read
      back by another job, by position; `tJoin`, `tSchemaComplianceCheck`, `tWarn` rules (2026-11-21, devlog_345;
      synthetic only — no fixture has either hand-over)
- [x] Eval set: 20 questions on fixture B with expected citations (`evals/talend/`, `talend-20`) (2026-11-21,
      devlog_345)
- [x] Items-export `.zip` read in place (fixture B's `jGenerateCalendar.zip`, `<archive>!/<member>`) (2026-11-21,
      devlog_345)
- [x] Generated Java under a Talend project's `poms/` is no longer read by the Java observer (2026-11-21,
      devlog_345)
- [x] Secrets in component-framework JSON (`PROPERTIES` `storedValue`) redacted at build (2026-11-21, devlog_345)
- [x] Talend's encryption key and escaped `enc\:…\:` values in generated `poms/` no longer stored (file observer
      skips `poms/`, redaction covers both); fixture B/C/D audit 0 stored (2026-11-21, devlog_345)
### Slice 2 — documents (RFC 0265)
- [x] RFC 0265 (2026-11-21)
- [x] Talend scope in `docs generate --layout estate` (`talend/`: projects, orchestration tree, a page per job with
      maps, lineage and findings, contexts, the assessment; source text behind the licence rule); fixture A: no
      Talend pages, "Talend jobs 0" (2026-11-21, devlog_347)
- [x] `ekos talend assess`: clone clusters, dead items, environment findings, probable defects; fixture B lists
      every §1.2 finding, 0 false findings on fixtures B–E after review (2026-11-21, devlog_347)
- [ ] Assessment: repository schemas nothing uses (needs a `UsesSchema` relationship); `tLogCatcher` messages
- [ ] Publish fixture B's Talend pages to a sandbox wiki (Confluence / Azure DevOps / GitHub) through the
      lakehouse-docs publishers
### Slice 3 — translation (RFC 0266–0268, extension)
- [x] RFC 0266: engine-neutral IR extracted from the Kettle crates (`etl-expr`, `etl-rel` in ekos-lakehouse); Pentaho
      golden manifests byte-identical on bench-gold, Pentaho's samples and AdventureWorks (2026-11-21, devlog_348,
      lakehouse a16af69)
- [x] RFC 0267 phase 1: Talend expressions (Java over `etl-expr`'s parser, Talend's rules, routine and `java.lang`
      catalogue) and the component lowering to `etl-rel` (lakehouse `talend-rel`); fixtures B 93%, C 87%, D 62%, E 73%
      of data components (2026-11-21, devlog_349, lakehouse 28dee30)
- [x] RFC 0267 phase 2: ELT maps through sqlparser, `tDBRow` / `tSnowflakeRow` as `Op::Statement`, tJavaRow
      `output_row.x = …` and `context.v = input_row.c` (watermarks: 12 queries in E now `rewritten`), digest custom
      routines, `Numeric.sequence` as a window, `tSampleRow`; `UNIQUE_MATCH` evidence from fixture B's generated code
      (tMap's library not in the fixture: stays `rewritten`); fixtures B 98%, C 89%, D 69%, E 100% (2026-11-22,
      devlog_350, lakehouse dcfdcff)
- [ ] RFC 0267 later: `tNormalize` (an unnest node), `tMysqlSCD` (a wider `Scd`, with RFC 0268's snapshots),
      `formatDateInUTC`, `replaceAll`, an array's `.length`; inlining a general routine body
      (`getLastDayOfMonth`, `getFirstDayOfMonth`, `compareDate` done with RFC 0268 phase 2)
- [x] RFC 0268 phase 1: `etl-dbt` (moved from `pentaho-dbt`, golden identical), `talend-dbt` (silver chains, gold by
      data-action rule, refs across jobs, files as sources, statements and watermarks reported, gates: Trino parse,
      anti-invention, no Java, ref cycles, readers of disabled models), `lakehouse talend scan` / `translate`; no
      model on B–E disabled by a gate, `dbt parse` accepts B and E (2026-11-22, devlog_351, lakehouse 95f458b)
- [x] RFC 0268 phase 2 idioms: SCD2 by hand → dbt snapshot (refused by name where the job differs), delete-then-insert
      → keyed merge, one `rej_` model per rejects table, write-back flag → no model, lookup on the target →
      `{{ this }}`, `--faithful`, `--locale` (weeks, month/day names), a `tJava`-set row count, scope gate; B 10 → 18
      enabled, E 17 → 25; five lowering defects found (`$path`, `schema.table.col`, empty connection fields, date
      context text, self-read) (2026-11-22, devlog_352, lakehouse devlog_28)
- [x] RFC 0268 phase 2 console and MCP: `ekos_talend_explain` (MCP, read-only, scoped) and `ekos talend explain`;
      `lakehouse talend report` (the saved translation, by project and component, with a data-flow graph); the
      console's Talend tab (projects, summary, data flow, models, patterns, components, original ↔ SQL, questions,
      proposal; scan and translate) (2026-11-22, devlog_353, lakehouse devlog_29)
- [ ] RFC 0268 phase 2 later: a keyed replace whose join on the target sits inside a chain of joins (E, 9 jobs)
- [x] RFC 0268 phase 3 differential run: sandbox (libvirt VM, isolated network, clean snapshot), runner
      (`scripts/talend-sandbox/run.sh` in the lakehouse), `lakehouse talend verify` (throwaway Trino, memory
      catalog); fixture B: 10/10 jobs ran, `DIM_CALENDRIER` (2,192 rows, 17 columns), `ODS_CATEGORIE`,
      `ODS_TYPE_CLIENT` equal, 0 differ, control passed; two translation defects found and fixed (2026-11-22,
      devlog_354, lakehouse devlog_30)
- [x] RFC 0268 phase 3 remaining: a second (incremental) run compared (fixture B: the original ODS jobs cannot load a
      change, their closing UPDATE violates their own NOT NULL columns; the snapshot does), the verification in the
      console's Talend tab, E's chained keyed replace (19, E 27/146 enabled), LLM fill-in for gaps through the
      router (Ollama without a flag; glm-4.7-flash 2/5 on C, qwen2.5-coder:3b 0/7), C–E stated as not verified by
      execution (no built jobs) (2026-11-22, devlog_355, lakehouse devlog_31)
- [ ] RFC 0268 later: `FACT_MOV_COST` (a delete of a computed key). C–E stay not verified by execution (decided
      2026-11-23: no built jobs, no headless build in Talend Open Studio, E is all Snowflake, C/D's runnable jobs
      write files, which have no model)
- [x] RFC 0269 phase 0 (EKOS for Python): spike crate `ekos-python` (PyO3 0.30, abi3, floor 3.10; read-only open that
      never creates, `status` / `search` / `get` / `refresh`), package skeleton `python/`, CI job; measured: wheel
      3.8 MB, search 0.09 ms, ledger byte-identical after reads, `manylinux_2_28` builds; RFC written with ten
      decisions (2026-11-28, devlog_357)
- [x] RFC 0269 phase 1: the read tools moved from `mcp.rs` to the shared crate `ekos-read` (MCP and Python run one
      implementation; parity test on one ledger); `ekos_runtime::store::detect` shared with the CLI; engine with 14
      reads, read scope, partitioned read-only, content-version warning; Python `Knowledge` / `KnowledgeAt` /
      `ekos.aio`, frozen dataclasses, `open(project=)`; 17 package tests, 100% coverage, Python 3.10 and 3.14;
      `wheels.yml` (six targets, zig manylinux, publish gated); `docs/python.md` (2026-11-28, devlog_358)
- [x] RFC 0269 phase 1: `wheels.yml` run by hand on f8e46c7c — all six wheels built; installed and imported on
      Python 3.10 and 3.14 (Linux x86_64 and aarch64, macOS arm64, Windows) and in Alpine (musl); macOS x86_64 built,
      not run (2026-11-28, run 46166384553)
- [ ] RFC 0269 later: a quickstart notebook on the LedgerSMB demo ledger
- [x] RFC 0269 phase 2: `ekos.Cli` (every command, argv built from `ekos commands --json`) and `ekos.Project`
      (add / init / compile / stages / status / sources / open), `ekos.aio` counterparts, `ekos-bin` wheel project
      (`python/bin`) and its `wheels.yml` jobs; review-class commands need `review=True` (2026-11-29, devlog_360)
- [ ] RFC 0269 phase 2b: `ekos.connect` (TCP + gateway; the console imports the package's client),
      embedded-vs-remote parity
- [x] `ekos` 1.6.1 published to PyPI by `wheels.yml` (trusted publishing; six wheels), `pip install ekos` checked in a
      fresh environment; examples in `python/examples`, docs on ekos.dev (2026-11-28, devlog_359)
- [x] RFC 0269 phase 2: `ekos-bin` registered on PyPI (trusted publisher, `PYPI_PUBLISH_BIN=true`); version 1.7.0
      tagged so `ekos` and `ekos-bin` publish together (2026-11-29)
- [ ] Python contribute ("Python as a source"): own RFC — a facts inbox compiled like any source, never direct appends
- [x] RFC 0270 R0 + R1 (RDF export): crate `ekos-rdf-gen` (pure; N-Quads, TriG, Turtle through oxttl), `ekos export rdf`
      (`--format`, `--as-of`, `--include claims,provenance`, `--kinds`, `--rel-kinds`, `--base-iri`, `--vocabulary`,
      `--read-scope`), `[rdf]`, generated `ekos.ttl`, `scripts/rdf-validate.sh` + `rdf.yml` (Apache Jena riot, TDB2
      load, SPARQL counts), `docs/rdf.md`; measured on LedgerSMB (422,572 quads, 10 s) and EKOS's own ledger
      (493,762 quads, 12 s) (2026-11-29, devlog_361)
- [x] RFC 0270 R2 (SPARQL): `ekos sparql` (Oxigraph 0.5 in memory over the export, feature `sparql`, on by default,
      +2.8 MB), default graph = description + facts, read-only (query parser only, no HTTP client), `--timeout` on a
      thread, `--max-rows`, table / W3C result formats / Turtle; `--read-scope`; console `GET|POST
      /api/workspaces/<id>/sparql`; ten portable queries in `docs/sparql/` each equal to EKL / `ekos_dependents` /
      `ekos_impact` / `ekos_state` (`sparql_e2e.rs`) and compared between Jena and `ekos sparql` in `rdf.yml` (devlog_362)
- [ ] RFC 0270: upgrade to Oxigraph 0.6 when released (quick-xml ≥ 0.41) and remove the audit exception in
      `scripts/audit.sh` (RUSTSEC-2026-0194 / -0195; RFC 0270 §11.6)
- [x] RFC 0270 follow-ups (devlog_364): MCP tool `ekos_sparql` on an engine the server keeps until the store changes
      (iDempiere, 5.16M quads: 139 s first query, 0.01–0.17 s after; 2.65 GB held); console `/sparql` through the
      scoped MCP client (open to a restricted reader) and a SPARQL page; iDempiere export measured (881 MB, 2 min 20 s,
      3.2 GB); `Engine` refuses at four running queries
- [x] RFC 0270 R3 (reach): JSON-LD (`--format jsonld`, `oxjsonld`, the same quads as N-Quads); column nodes from a
      table's `columns` (`ekos:hasColumn`, UUID v5 ids, the `rdf:JSON` literal kept); `ekos_read::rdf` behind MCP
      `ekos_rdf_export` (scoped, at most 500 objects) and `Knowledge.rdf()`; console `GET /api/workspaces/<id>/rdf`
      and the RDF link on the graph page; query `11-columns.rq` (devlog_363)
- [x] RFC 0270 R4 (inbound): `[semantics] ontology` reads a SKOS vocabulary in Turtle
      (`Vocabulary::from_turtle`), equal to its YAML equivalent; RDF/XML refused (devlog_363)
- [x] RFC 0270: `ekos.ttl` served at `https://ekos.dev/ns` (Turtle, or the term page for a browser; site repo
      `tools/sync_vocabulary.py` + nginx); the article drafted in `marketing/drafts/2026-11-30-rdf-sparql-article.md`
- [x] v1.8.0 (2026-11-30, devlog_365): RFC 0270 released; console query links, object query, export block; site
      `/rdf/` examples and `/demo/` feature blocks
- [ ] Release follow-ups from v1.8.0: run the Python package's tests on Windows in CI (a Windows-only test
      failure reached the release); `ekos-bin` is still not on PyPI
- [ ] RFC 0270: publish the article (owner); streaming export for ledgers several times iDempiere's size; SPARQL in
      the Python package

## RFC 0271 — BIRD on PostgreSQL (2026-12-02)

- [x] `sqlexec::Db` over SQLite and PostgreSQL (`pgexec.rs`: a thread per database, read-only role
  required, psycopg2-equal cells); per-engine profile and value SQL, with SQLite's unchanged
- [x] Suite `dialect = "postgres"` + `[postgres] url-env`; `evals/bench/bird-mini-dev-pg`; the
  prompt's engine and identifier quoting follow the database
- [x] Live suite `crates/evals/tests/bird_pg_live.rs` (`EKOS_BIRD_PG_ADMIN_URL`)
- [x] ekos-text2sql-bird: `pg/load-minidev.sh`, `pg/fetch-minidev.sh`, `pg/minidev.sh`,
  `docker-compose.pg.yml`, `cells/k2-sonnet-anthropic.toml`, `run.sh` with `PG_URL`
- [ ] The Sonnet 5.5 run on all 500 questions (needs `ANTHROPIC_API_KEY`; $30 cap approved)
- [x] v1.8.1 (2026-12-02): RFC 0271 released; pinned in the BIRD package's PostgreSQL image

## RFC 0272 — BIRD on MySQL (2026-12-02)

- [x] `myexec.rs` (a thread per database, `SHOW GRANTS` check, utf8mb4, pymysql-equal cells over the
  text protocol); `Dialect::Mysql`; MySQL profile SQL with binary collation for distinct text
- [x] Suite `dialect = "mysql"` + `[mysql] url-env` (`ServerSpec`); `evals/bench/bird-mini-dev-mysql`
- [x] Live suite `crates/evals/tests/bird_mysql_live.rs` (`EKOS_BIRD_MYSQL_ADMIN_URL`)
- [x] ekos-text2sql-bird: `fetch-minidev.sh <edition>`, `mysql/`, `sqlite/minidev.sh`, `MYSQL_URL`
- [x] v1.8.2 (2026-12-02): RFC 0272 released; pinned in the BIRD package's Mini-Dev images

## RFC 0273 — Prompt caching for text-to-SQL (2026-12-02)

- [x] `LlmRequest::cache_prefix`; Anthropic provider breakpoints (schema prefix + conversation end),
  no empty system cache block
- [x] Agent + benchmark pass the prefix; cache tokens and cache prices in reports (`report::Price`)
- [x] Offline end-to-end check against a stand-in Messages API
- [x] v1.8.3 (2026-12-02): RFC 0273 released
- [ ] Measure the saving on a real run (Mini-Dev, three models)

## RFC 0274 — BIRD-CRITIC: fixing SQL a user reports as broken (2026-12-04)

- [x] RFC 0274 written and accepted
- [x] `ekos eval critic prepare | run | report`; suite `bird-critic-flash` (pinned tasks, schemas, dumps)
- [x] Sandbox on BIRD's PostgreSQL 14.12 server: rolled-back transactions, escape statements refused, live test
- [x] `score.sh`: BIRD's own evaluator at a pinned commit; gold mode 199/200
- [x] Flash, Claude Haiku 5.5: baseline 47.5%, EKOS agent 54.0% ($0.59 of the $5 cap, smoke tests included)
- [ ] The 530-task PostgreSQL set and the open set (MySQL, SQL Server, Oracle)
- [ ] A ledger-built context pack for the critic databases, measured against `ekos-haiku`

## RFC 0275 — The dialect reference, and a local model that prepares (2026-12-04)

- [x] RFC 0275 written and accepted
- [x] Failure analysis first ($0): K2 tune 0 of 46 failures from SQLite's dialect; BIRD-CRITIC baseline
  4 of 14 execution errors are PostgreSQL syntax, and the agent's sandbox already fixes nearly all
- [x] `SqlDialectParser::reference()` (`DialectReference`, `RefEntry`); SQLite 3.54 and PostgreSQL 14
  function lists read from the engines, 18 + 17 sourced entries, tests (live PostgreSQL)
- [x] `L015` (a function the engine lacks) in `ekos sql check` / `ekos_sql_check`; repair hints from engine
  errors; cell flags `dialect-reference` (bench, BIRD-CRITIC)
- [x] Local screen on 60 tune questions ($0): XiYanSQL-3B 8.3%, OmniSQL-7B 25.0%, Arctic-R1-7B 21.7%
  (K2 Haiku 78.3% on the same slice); 1 of 29 execution errors is a dialect error (`STR_TO_DATE`)
- [x] Gate failed (best 25% < 40%; all three together 33%): the preparer is not built, no paid run, $0 spent.
  Local models are right where K2 is wrong on 3 of 60 questions, the ceiling for any preparer
- [x] MySQL reference (8.4, the BIRD MySQL server; own words, URL citations) and `ekos_sql_check`
  `topics` argument — RFC 0277

## RFC 0276 — More knowledge for text-to-SQL (2026-12-05)

- [x] Part 0 ($0): K2's 48 tune failures tagged — placeholder 5, format 6, grain 3, twin 3, entity 4,
  repeated 1, pattern 3, reading 23 (`evals/bench/bird-mini-dev/analysis/rfc0276-failures.md`)
- [x] Part A: `sqlgen::conventions` + profile v6 (`profile-version = 3` cells)
- [x] Part B: pattern entries in the SQLite / PostgreSQL references, `sqlgen::patterns`, cell flag `patterns`
- [x] Part C: `VerifiedQuery` (files under `queries/` with `-- verified-by:`), view definitions as estate
  examples, `similar_queries` tool, `ekos sql examples`, `ekos sql generate --save-as`
- [x] Part D: shared, approved annotations and confirmed code meanings as table notes
- [x] Part E ($1.44 of $3): conventions +4.5 on tune, +2.3 on hold (77.8% vs 75.5%, p = 0.34); query
  shapes add nothing on top
- [x] Live databases: conventions from `ekos profile run` (signal `conventions`), so `ekos sql generate`
  sees them — RFC 0277

## RFC 0277 — Text-to-SQL knowledge follow-ups (2026-12-05)

- [x] RFC 0277 written and accepted
- [x] `observation-sdk::conventions` (SQL per engine, counts and short code literals only); run on
  PostgreSQL 16, DuckDB, ClickHouse 24.8 and Oracle XE 21
- [x] `ekos profile run` signal `conventions` → `<state>/profile/conventions.json`; `Schema::add_measured`
  and repeated-group notes in `sql_check::schema_for`; BIRD `california_schools` + `formula_1` on
  PostgreSQL end to end (16 tables, 3 s)
- [x] MySQL 8.4 reference: 399 functions from `mysql.help_topic`, 18 entries + 6 query shapes, live test
- [x] `ekos_sql_check` `topics`
- [x] Twin columns on live databases: salted signatures in the database, exact shared-value check, same
  schema only; `california_schools` on PostgreSQL finds the bench's 17 twin columns
- [x] Measure the conventions on the BIRD PostgreSQL / MySQL suites (Haiku, tune, $1.15 of $2):
  PostgreSQL +5.6 (70.2 → 75.8, CI excludes 0); MySQL +1.5 (72.2 → 73.7, not shown) after the integer
  cast became the engine's own (`SIGNED`; MySQL refuses `CAST(x AS INTEGER)`)
- [x] Read why MySQL gains less (RFC 0277 §6.1): not from the notes (net +5 PostgreSQL, +2–3 MySQL);
  the gap is in flips no note explains, about one standard deviation of Haiku's resampling noise;
  MySQL's K2 already answered several (it compares text with numbers numerically). The integer
  cast did not cause the first −1.5 (repairs fixed it)
- [ ] Convention notes: say that a format's exceptions need their own test (`High Grade` `'K'`; on
  MySQL a failed cast is silently 0), and that a twin is not a synonym (prefer the named table)
- [ ] Repeat runs per arm before reading an engine difference of under ~3 points

## RFC 0278 — Talend / Pentaho → dbt with proof (2026-12-06)

Plan: `docs/plans/talend-pentaho-completion-plan.md`. RFCs 0279–0288 reserved, one per slice.

- [x] S1: umbrella RFC 0278 + Phase 0 — `tools/corpus-eval` in ekos-lakehouse (scoreboard, root
  causes, `dbt parse` gate on the lakehouse's own project files, `compare`), `corpus.toml` (29 projects,
  full commits, licences), `scripts/corpus-fetch.sh`; EKOS `talend-fixtures.sh --corpus` +
  `talend-census.py --corpus` → `evals/talend/corpus-census.json` (D4 oracle: Cookbook 79 jobs)
- [x] S2 (2026-12-07, devlog_376; lakehouse devlog_33): D1 shared cascade in `etl-dbt`, D2 schema in
  the alias + relation gate, D3 quoted YAML names + file names without a value are questions, D4 `Role::Unplaced`
  + `TALEND007`, D5 Dagster group in `meta`, «no input» split three ways; every corpus package passes `dbt parse`
  (Talend 99/99, Pentaho 13/13 ×2), ratchet list empty, `relay` gone, Talend 2 048 / 3 520
- [x] S3 C1 file inputs (RFC 0279, 2026-12-07, devlog_377; lakehouse devlog_34): `SourceQuery::File`,
  `kettle-rel::files`, `pentaho_files` sources with the landing spec, Kettle's text conversion in SQL (execution
  test on Trino); Pentaho pg 2 495 → 3 452 translated, TPC-DI 85 %, «file inputs not translated» 0
- [ ] S10 must also fix: TPC-DI `MarketingNameplate` (JavaScript) generates SQL that does not parse as Trino
- [x] S4 C2 any engine as a source (RFC 0280, 2026-12-07, devlog_378; lakehouse devlog_35): `SqlEngine`,
  `SourceMap` + `[[extensions.lakehouse.etl-sources]]`, `source_sql.rs` per engine (PostgreSQL, MySQL, SQL Server,
  Oracle; core for Snowflake/H2) checked live through Trino `system.query`; Pentaho native 2 071 → 3 562, MARLO-BI
  1.3 % → 56 %; fixed RFC 0204's `concat` / `greatest` / `least` and `rtrim` on tabs
- [ ] Follow-up (RFC 0280): silver model names that include the source when two lakehouse sources land one table
  (breadboard's JD Edwards tables via Oracle and SQL Server); Oracle rows of the execution test (not run)
- [ ] Follow-up: a gold model whose target columns have no known type prints `SELECT  FROM …` (Trino gate disables
  it; breadboard 31) — name the reason instead
- [x] S5 `etl-verify` (RFC 0281, 2026-12-08, devlog_379; lakehouse devlog_36): engine-neutral comparer, per-column
  differences, explicit tolerances, mutation check (fixture B 8/11 killed, own and generated inputs), test-data
  generator from the IR + `lakehouse talend gen-inputs`; fixture B report unchanged on the new crate
- [ ] Follow-up (RFC 0281): reasons for fixture B's 3 surviving mutants (a person writes them); path coverage per
  hop needs S6/S8 runners; generated inputs for a database source (CSV writer exists, no runner loads it yet)
- [x] S6 Pentaho runner (RFC 0282, 2026-12-08, devlog_380; lakehouse devlog_37): PDI CE in a Docker sandbox
  (owner-supplied zip), `pentaho verify | gen-inputs | plan-verify`, harness shared with Talend (fixture B
  identical); SICONV 4 equal / 6 differ / 1 n.v., TPC-DI 5 / 1 / 2, samples 2 of 2 equal; five translation bugs
  found and fixed (dimension min/max dates, unknown member, lookup default '0', `parse_datetime` zone)
- [ ] Follow-up (RFC 0282, S10): null business keys and duplicate keys in one load (Kettle DimensionLookup vs
  dbt snapshot); target table column types not applied (TPC-DI `dimtime`: integer rounding, `time` columns);
  customer packages in a VM; TPC-DI on DIGen data; run 2 for Pentaho; JSON / YAML / Excel / XML generated inputs
- [x] S7 Talend coverage (RFC 0283, 2026-12-08, devlog_381; lakehouse devlog_38): generic JDBC components
  (engine from the URL / driver, a context default marked `rewritten`), custom routines inlined from their
  source (guards, locals, one return, rethrowing `try`; Calendar truncation, FastDateParser, Date millis) and
  checked against the routine's own Java in a JDK container, multi-statement `tDBRow` split in order; oVirt
  21 % → 87 %, Talend 2 048 → 2 368; fixed: queries with no table name read through no connection,
  `StringHandling.CHANGE` lowered as a plain replace
- [ ] Follow-up (RFC 0283): `Float.parseFloat` needs a 32-bit `real` type in `etl-expr`; `StringHandling.COUNT`
  (overlapping matches), `String.format`; a `StringBuilder` loop (AODN `rpad`, `convertToTitleCase`); oVirt's
  history-database queries checked live and its jobs run end to end (S8)
- [x] S8 Talend Linux runner (RFC 0284, 2026-12-09, devlog_382; lakehouse devlog_39): `scripts/talend-sandbox/`
  `build.py` (built jar → classes → the Studio's generated Java compiled offline), `run.py` (Docker, job in the
  database's network namespace, no route out), `compare_runs.py`, `codegen.py` (the Studio's code generator
  headless, `docker/verify/talend-codegen`); `talend build-inventory` / `plan-verify`; fixture B verifies without
  the VM (252/252 dumps equal to the VM run, also from Java generated from `.item` files only); oVirt runs one
  pass on generated data, no enabled model compared yet (5 two-writer tables, 3 ambiguous lookups, 1 upstream)
- [ ] Follow-up (RFC 0284): the ambiguous `lk.rowN__x` column in oVirt's `tMap` lookup SQL; a table written by
  two outputs (oVirt's configuration tables: append + closing rows) as one model; oVirt run 2; fixtures C and D
  through the code generator need the libraries their components name and a Studio of their patch level
- [x] S9 orchestration (RFC 0285, 2026-12-09, devlog_383; lakehouse devlog_40): `Expr::Var` + the `ekos_var`
  macro (typed literals, refuses a value not of its kind; checked against real dbt + Trino), every Talend context
  variable a model reads is the dbt var `context__x`, Kettle `${VAR}` / Get variables / System info / Block until;
  fidelity `orchestrated`; `orchestration/<package>.yml`; daily and dynamic Dagster partitions (`dagster/etl.py`);
  `talend land` / `talend check-built`; fixture B's ODS jobs run as a daily-partitioned Dagster asset on Iceberg,
  both partitions equal model for model to `talend verify`. Found by running: Iceberg reserves `$path` (landed
  column now `ekos_file`); dbt's check snapshots version every row when `check_cols` are upper case
- [ ] Follow-up (RFC 0285): `tFlowToIterate` over a relational subjob as a join; Kettle rows from/to result and
  Set variables between transformations; `globalMap.put` of a computed value (resolution `computed`); file names
  a Kettle variable builds (transmart's `${DATA_LOCATION}/${FILENAME}`, 577 gaps) as a dynamic partition;
  a key sensor for dynamic partitions
- [x] S10 semi-structured + expression tail (RFC 0286, 2026-12-09, devlog_384; lakehouse devlog_41): `Op::Unnest`;
  Kettle Split field to rows, Field splitter, Row (de)normaliser, Data validator (valid rows), Generate random value;
  Talend tNormalize / tDenormalize / tExtractDelimitedFields; MySQL group_concat and CONCAT. **Probes**: the sandbox
  captures one step's rows (Kettle: an added Text file output in its copy; Talend: the job's own delimited file) and
  verify compares them; samples 19/20 equal, Packt 3/3, group_concat 5/5 against MySQL. Pentaho 5 611 → 5 950
- [ ] Follow-up (RFC 0286): Kettle JavaScript compatibility mode (43 gaps; fixture: script-values-mod plugin samples);
  Json input from a field (needs a fixture with plain paths); tExtractJSONFields; validator error fields;
  group_concat(DISTINCT …) ordered by another expression (20)
- [x] S11 evidence pack (RFC 0287, 2026-12-09, devlog_385; lakehouse devlog_42): `VerificationRun` and
  `TalendTranslation` facts (hashes, per-table results, control, mutation score, tool versions; never a row value),
  human-only `lakehouse migration answer` / `sign-off` (stale when the translation or its runs change),
  `lakehouse migration evidence` → evidence.html + evidence.json + manifest.json from ledger facts only; «proven
  by execution» only with a passing run and control. Packs byte-identical on rerun: oVirt DWH 0/16, fixture B
  1/14, Packt 3/49, Kettle samples 11/127
- [ ] Follow-up (RFC 0287, with S12): wiki upload of the pack; console Talend/Pentaho evidence tab; MCP tool;
  PDF; RFC 0214's licence gate for source text instead of `--with-source-text`
- [x] S12 Part A (RFC 0288, 2026-12-09, devlog_386; lakehouse devlog_43): `lakehouse migrate run|status` (steps derived
  from the ledger and files, resumable, stops where a person acts), blocking questions stop sign-off, MCP
  `ekos_migration_status` / `ekos_migration_evidence`, console Migration tab; oVirt DWH and Kettle samples packs
  published in ekos-lakehouse `docs/demos/`
- [x] S12 Part B (RFC 0288, 2026-12-09, devlog_387; lakehouse devlog_44): MySQL in the Pentaho sandbox,
  `gen-inputs --create` (tables from the SQL text and the Kettle steps), the run's catalog to the translation,
  `migrate run --sandbox`; CCAFS pack published (194 transformations run, 22 tables equal, 18 differ)
- [x] RFC 0289 (2026-12-10, devlog_388; lakehouse devlog_45): a Kettle dimension keeps one row per key, the
  last repeat in the order the transformation states (Sort rows, a source `ORDER BY`, carried through steps
  that keep it); with no stated order `verify` reports `order_dependent`, never equal, and the pack never
  counts it as proven. Also fixed: a null key is a dimension row of its own, Kettle's unknown member only with
  a first row. CCAFS 22 equal / 18 differ → 23 / 15 order-dependent / 2; SICONV 4 / 6 → 9 / 1 / 0
- [ ] Follow-up (RFC 0288): the source database's own functions (MARLO's `is_QA_ready`) as stubs only with a
  person's definition
- [x] RFC 0290 (2026-12-10, devlog_389; lakehouse devlog_46): Talend `migrate run --sandbox` with generated data
  (`run.py --catalog` → `talend gen-inputs --plan --root` → runner); `gen-inputs.sh` now calls the command;
  plan value `create_in`; runner root = the observed directory. oVirt from an empty workspace in one call, same
  result as `ovirt-r11` (0 of 16 proven: every table blocked by RFC 0284's translation follow-ups)
- [x] RFC 0291 (2026-12-10, devlog_390; lakehouse devlog_47): Pentaho models built by dbt on Iceberg through Dagster
  (`pentaho repo | land | check-built`, `ccafs-iceberg.sh`); CCAFS: all 151 tables give the in-memory verify's result
- [x] Pentaho → dbt → Iceberg demo (2026-12-10): narrated video (11:27, local `~/PycharmProjects/ekos-pentaho-iceberg-demo`),
  article `ekos-article-pentaho-dbt-iceberg.md` + teaser, ekos.dev page `/pentaho-to-dbt-iceberg/` (site commit 6eb0181,
  not deployed); fresh CCAFS run reproduced RFC 0291's numbers. Publishing (YouTube, Medium/LinkedIn, deploy) is the owner's
- [ ] Follow-up (demo): Kettle recovery keeps a trailing `;` in a Table input's source name
  (`results_dashboard_powb_milestones_info;`), so curated docs' lineage links no table for it
- [ ] Follow-up (RFC 0289): a type 2 field that changes between repeats of a key in one load (Kettle writes a
  version per change, CCAFS `dim_tags`); Talend's SCD components; Kettle's case-insensitive sort; CCAFS
  `stg_trainees_2018_fact` (not a dimension) unexplained

## RFC 0292–0297 — Data-project documentation profile (2026-12-10)

Proposed 2026-12-08 as 0281–0286 (renumbered: those numbers were the ETL-verify series). One documentation tree
for a data project, mapped onto the standard deliverables (DAMA-DMBOK, C4, ISO/IEC 11179, OpenLineage, ADRs),
with a coverage page. Default level `auto`.

- [x] P1 — RFC 0292 (EKOS, 2026-12-10, devlog_391): `profiles/data-project.yaml` + parser/validation; `estate::Layout` path map;
  `ekos docs generate --layout data-project [--profile] [--include <generator>=<dir>]`; extended front matter
  (`doc_id`, `purpose`, `owner`, `status`, `version`, `last_updated`, `ledger_commit`); merged home and glossary;
  `architecture/other/`; `coverage.md` (+ the coverage in `<state>/docs/data-project.json` until RFC 0297's twin
  choice); byte-identical rerun; slot-coverage + e2e tests. iDempiere 1,128 pages in 80 s, 0 broken links. Also
  fixed: `render_sequence_diagrams` 363 s → 0.2 s on iDempiere, curated pages differing between runs
- [x] P1 — RFC 0292 (ekos-lakehouse, 2026-12-10, lakehouse devlog_48, `1420c76`): lakehouse-docs `Generated: <today>` → pipeline commit date; step 2 runs
  lakehouse-docs into staging and calls the composer with `--include lakehouse-docs=<dir>`; Pagila renders as
  one tree; the three publishers publish it unchanged (952 pages, iDempiere + the Pagila fixture as pipeline; a real
  Pagila project end to end is still to do)
- [x] RFC 0293 (2026-12-10, devlog_392; lakehouse devlog_49) — modeling levels (conceptual / logical / physical, source and target), data dictionaries,
  dimensional model, history strategy, naming conventions. iDempiere + Pagila fixture: all 11 generated, Must 2 → 8 of
  20, 61 diagrams render with mmdc; a real Pagila pipeline end to end still to do
- [x] RFC 0294 (2026-12-11, devlog_393; lakehouse devlog_50, `2495c8d`) — STM per layer pair, transformation specs (`TR-nnn`,
  steps rendered from the SQL AST), system-level lineage, pipeline catalog, error handling, business rules (`BR`),
  requirements (`REQ` from a file, `CON` by default), stable ids in `_ekos/ids.json`. iDempiere + Pagila fixture: all
  seven generated, Must 8 → 11 of 20, 39,801 links, 0 broken; 0 of 10 specifications partial
- [x] Follow-up (found by RFC 0294's publisher run): the curated `SequenceDiagrams.md` of iDempiere holds 33,576
  diagrams in 13.6 MB — capped by RFC 0298 (a14ca41f): 30 drawn (155 KB), the rest counted
- [ ] Follow-up: the 30 sequences drawn in iDempiere's `SequenceDiagrams.md` are all migration scripts with
  participants named `file.sql#1:20` — prefer pipeline transformations, name steps by what they do
- [ ] Follow-up (RFC 0294): requirements from ledger documents tagged as requirements; specifications straight from
  the recovered Pentaho/Talend IR (today: from their dbt translations)
- [x] RFC 0296 (2026-12-11, devlog_394; lakehouse devlog_51) — DQ rules in standard form (`DQ-nnn`: dimension,
  threshold, severity, technical / business, last result), one ADR file per decision, four-level classification,
  RACI ownership, metadata page; risk and debt registers merged by the composer from both generators; review
  decisions as ADRs from the estate. iDempiere + Pagila fixture: Must 11 → 13 of 20, all 22 integrity findings in
  the risk register, 39,933 links, 0 broken
- [ ] Follow-up (RFC 0296): access control read from Trino / Polaris grants (GOV-ACL is a manual stub);
  classification overrides as review decisions in the ledger (today `[governance.classification]` in
  `lakehouse-docs.toml`); a freshness rule from the SLA when dbt has no freshness test
- [x] RFC 0295 (2026-12-11, devlog_395; lakehouse devlog_52) — source systems, logical data flow, integration
  patterns, lifecycle, consumers, C4 L1–L3 (Mermaid C4 from declared compose / Helm / Terraform files), deployment,
  security, technology stack, NFR, capacity, monitoring, a runbook per pipeline, backup/recovery, CI/CD;
  `lakehouse runs --json` for run history. iDempiere + Pagila fixture: Must 20 of 20, 39,996 links, 0 broken
- [ ] Follow-up (RFC 0295): run the local iDempiere demo pipeline with run reports, then `collect`, so its runbook and
  NFR show measured run times and freshness (its ledger holds no run fact today); an LLM provider in the context
  diagram from the project's model settings
- [x] RFC 0297 (2026-12-11, devlog_396; lakehouse devlog_53) — `_model/` twin (datasets with ISO/IEC 11179 fields,
  `stm.csv`, registers, ids, coverage, design-time OpenLineage, manifest with hashes), the `[docs.twin] publish`
  choice (asked at a terminal, refused without one, `ekos docs twin`), `ekos docs check` (ledger, twin,
  manual-section drift, coverage; `--live` on `lakehouse docs check`), publishers `--twin attach|skip`. iDempiere +
  Pagila: 913 twin files, check clean fresh and failing on a hand edit; 17 OpenLineage files valid
- [x] Data-project demo on Pagila (2026-12-12, devlog_397; ekos-lakehouse devlog_54, `docs/demos/data-project/`):
  four EKOS fixes found by it — PostgreSQL 18 catalog (`contype 'n'`), a database back in an earlier state read as the
  latest build saw it, `[docs-estate] exclude`, extension members left to the extension
- [x] Follow-up (demo, 2026-12-14, devlog_402): `ekos coverage` reported `ZERO dbt` for a lakehouse pipeline (dbt
  evidence is project-relative; SQL steps cite `file.sql#n`) — fixed; `docs twin` wrote an empty `[docs]` — fixed
- [ ] Follow-up (demo): the data-project home's purpose section could take lakehouse-docs.toml's `purpose` (needs the
  twin to carry it; today the demo's is written by hand)
- [ ] Follow-up (RFC 0297): source-column classification in the source datasets (today only on the bronze datasets);
  check that a twin dataset agrees with its page's content, not only that the page exists
- [x] RFC 0298 (2026-12-12, devlog_398; lakehouse devlog_55) — documentation people can read: `docs check
  --readability` (R1–R15, `[docs.readability]`, `--strict`) and reader evals (`evals/docs-reader/`); the reference
  rewritten by the rules (one page per table, labelled codes, patterns, no blanks, banners, unfilled sections out of
  sight, reader-first home); `guide/` (ranking, entities, areas, processes, questions, attention, `source/scope.md`,
  `_model/ranking.json`, fact sidecars); `--narrate` with the claim check and review markers; publishers put the
  guide first. iDempiere 12,097 → 326 warnings, 0 → 5/5 reader questions; Pagila 566 → 72, 0 → 5/5
- [x] Follow-up (RFC 0298, 2026-12-12, devlog_399): a PostgreSQL enum type's labels in the estate — pg-live reads
  `pg_enum`, the postgres plugin puts them on each column of that type, the catalog pass keeps them as
  `enum_values`, and the table page and its codes section list them (Pagila's `film.rating`)
- [x] Follow-up (RFC 0298, 2026-12-14, devlog_400): a live `--narrate` run on a hosted model — Sonnet 5.5 through
  OpenCode Zen, iDempiere's 40 blocks, $0.08; it found the claim check splitting `… table. [F1]` wrongly (fixed)
- [x] Follow-up (RFC 0298, 2026-12-14, devlog_401): the guide names a referenced table by its dictionary business
  name in sentence case ("refer to a business partner", not "c bpartner"), drops a module prefix ("Asset
  transfer") and picks "a"/"an" ("an RMA"); the narration facts use the same words
- [x] Follow-up (RFC 0298, 2026-12-14, devlog_403, found recording the "EKOS + AI" demo video): the claim check
  splits at blank lines (a model's "Here is the documentation:" lead-in is its own sentence and goes) and drops
  a connective ("Additionally,") left without the sentence it pointed back to; the attention page is filled in
  memory before writing, so a second `docs generate` writes nothing; ekos-lakehouse `lakehouse docs generate
  --narrate [--allow-metered]` (the target-catalog exclusion holds for a narrated run)
- [ ] Follow-up (RFC 0298): the claim check verifies citations, not meaning — llama3's cited "payments made to
  customers" was kept (Pagila, 2026-12-14). A check that the sentence's subject/direction matches its fact, or
  a second-model verifier, before a narrated block can be marked anything but drafted
- [ ] Follow-up (RFC 0298, found re-recording the demo on 0fa6b941): after the claim check removes sentences, a kept
  one can open with an anaphoric "This means that / This allows us / This ensures" pointing at a removed sentence
  (Pagila: category, film_actor, film_category, film_embedding with llama3). Drop "This means that" as a
  connective; for a bare "This …" with nothing kept before it, prefer the template text
- [ ] Follow-up (RFC 0298): a live Azure DevOps wiki check of `<details>`

## RFC 0299–0304 — Data Platform program, Phase 1: ekos-cdc with Oracle (2026-12-15/16)

Program RFC 0299 (seven tools, drafted as 0270–0291, filed +29). Code in `alexeyban/ekos-cdc`.

- [x] P1.1 spike: LogMiner from Rust — GO with three conditions (`ekos-cdc/spikes/oracle-logminer/FINDINGS.md`)
- [x] RFC 0300 (architecture), RFC 0301 (conformance harness), RFC 0302 (Oracle connector) — accepted
- [x] P1.2 `cdc-core`: Connect schemas in the JSON converter's layout, envelope/key, logical types, config, filters
- [x] P1.3 offsets (file, Debezium's keys, exact resume inside a transaction) and schema history (file)
- [x] P1.4 transaction buffer with spill to disk (two-pass commit, property test)
- [x] P1.5 Oracle snapshot (`AS OF SCN`, include-list order, Debezium's markers, ORA-01466 wait)
- [x] P1.6 streaming: LogMiner windows, log switches, archived logs, DDL → schema history, hybrid decoder for `COL n` rows
- [x] P1.7 type mapping (every type in RFC 0302 §6, all handling modes)
- [x] P1.8 sinks: stdout, file, Kafka (idempotent), HTTP
- [x] P1.9 conformance harness `cdc-conf` (live / record / golden / perf), 16 scenarios, Debezium 3.7.1 recordings
- [x] P1.13 performance run against Debezium on the same host (`ekos-cdc/COMPATIBILITY.md`)
- [x] P1.14 docs (quick start, configuration, migration from Debezium, operations), container image
- [x] P1.10 / RFC 0303: Iceberg bronze sink (ekos-cdc `cdc-sink-iceberg`), idempotent by position (`ekos-cdc.progress`), `LakehouseCdcProgress` facts (devlog_405)
- [x] P1.11: `lakehouse plan` proposes `cdc` when `ekos-cdc preflight --json` passes (keyed tables without LOBs); `cdc/<source>.properties`; `lakehouse cdc preflight|run|status|resnapshot`; reconcile waits for bronze (devlog_405)
- [x] P1.12 / RFC 0304: incremental snapshots and the signal table; conformance scenario `incremental-snapshot` (17 scenarios) (devlog_405)
- [x] iDempiere end-to-end (Phase 1 exit): invoice created, changed, deleted in iDempiere 12's web UI on Oracle XE → Kafka and bronze with the same commit SCNs; 850 CDC tables reconciled (849 green; M_COST: the plan's measured scale is stale, caught as designed) (devlog_405)
- [ ] Follow-up: NATS sink (RFC 0300 open question), PostgreSQL / Kafka-topic offset stores, `lob.enabled=true`
- [ ] Follow-up: resumable snapshot by key ranges (RFC 0300; v0.1 restarts an interrupted snapshot, as Debezium)
- [ ] Follow-up: RAC (several redo threads — modelled in the offset, not tested), Oracle 19c run of the harness
- [ ] Follow-up: the narrated Phase 1 video (the run is recorded in devlog_405; screenshots in the session only)
- [ ] Follow-up: a 10-million-row snapshot run (the harness compares up to 1,000 rows; the Iceberg live test 60,000)
- [ ] Follow-up: `lakehouse sync` re-measures an unconstrained NUMBER whose data outgrew the planned scale (M_COST)
- [ ] Follow-up: an incremental-snapshot row replayed after a crash gets a new watermark position, so it can land twice in bronze (`load`, same values; silver unaffected)

## RFC 0305 — Data Platform program, Phase 2: ekos-cdc with SQL Server (2026-12-16)

Plan: "ekos-cdc SQL Server: Phase 2 plan" (the plan's RFC "0276" is filed as 0305). Code in `alexeyban/ekos-cdc`.

- [x] P2.1 spike: Debezium 3.7.1's SQL Server connector recorded against SQL Server 2022 (every type, update pairing, LOB before images, PK update, defaults); `tiberius` 0.13 reads every type, TLS on and off; money needs a cast (RFC 0305 §3) (devlog_406)
- [x] P2.2 RFC 0305 (accepted) with the contract findings against RFC 0300 (§11) (devlog_406)
- [x] P2.3 test bed `conformance/compose/sqlserver.yaml` (SQL Server 2022 + Agent, Kafka, Connect) + `prepare-sqlserver.sh`; golden recordings for 28 scenarios (devlog_406)
- [x] P2.4 streaming: LSN windows (`max.iteration.transactions`), `direct` and `function` modes, merge by commit LSN / command id / seqval / operation, 3+4 pairing, `event_serial_no`, LOB placeholders by update mask, resume inside a commit (devlog_406)
- [x] P2.5 snapshot with the five isolation modes and Debezium's locking (devlog_406)
- [x] P2.6 type map in every handling mode; defaults as Debezium parses them (quirks included) (devlog_406)
- [x] P2.7 capture-instance switching (`ALTER`, `ddl: N/A`), a table enabled mid-stream (`CREATE`), history by LSN (devlog_406)
- [x] P2.8 `database.names`: one offset and snapshot per database, topics with the database (devlog_406)
- [x] P2.9 (ekos-cdc side) preflight + DBA script: CDC on database/tables, Agent, grants (by schema when the user sees nothing), capture instance vs table columns, types not captured, partial keys, hidden alias types (devlog_406)
- [x] P2.10 conformance: 6 shared + 23 SQL Server scenarios identical to Debezium 3.7.1 live; `golden` in CI (`sqlserver-golden` job); `import --from-debezium` takes per-database offsets (devlog_406)
- [x] Exit 3: AdventureWorks2022 → Kafka and Iceberg bronze; order created, changed, deleted; 68 of 68 tables reconciled (V1/V2/V3 + planted control) (`ekos-cdc/demo/adventureworks`) (devlog_406)
- [x] P2.9 (lakehouse side) / exit 4: SQL Server as a lakehouse source engine (RFC 0322); `lakehouse plan` proposes `cdc` for 64 of 68 AdventureWorks tables, lakehouse reconcile 68/68 green with the control (devlog_407)
- [ ] Follow-up: incremental snapshots and the signal table for SQL Server (RFC 0304's design; the code is in the Oracle connector)
- [ ] Follow-up: Entra ID logins (S3); heartbeats; SQL Server 2019 and Azure SQL runs (S1/S2)
- [ ] Follow-up: detect a position lost to the cleanup job (needs each capture instance's object id remembered; Debezium has no check either)
- [ ] Follow-up: the Iceberg sink's namespace template has no `{database}`: two captured databases with the same `schema.table` share a bronze table
- [ ] Follow-up: the narrated Phase 2 demo video (the run is recorded in devlog_406 and `demo/adventureworks/results/`)

## RFC 0321 / 0322 — T-SQL as a language; SQL Server as a lakehouse source (2026-12-17)

- [x] `crates/tsql`: `GO` batches, `sqlcmd` lines, nesting comments, routine headers, a statement parser into `ProcedureIr` (devlog_407)
- [x] `TSqlAnalyzerPass` for `mssql`/`tsql`/`synapse` files; the live catalog's routines through the same reader (signature → statements) (devlog_407)
- [x] `mssql` preprocess: batches, scripted DDL rewrites, line numbers kept; `MS_Description` as descriptions; views from T-SQL files; SQL Server built-ins in `ekos check refs` (devlog_407)
- [x] Microsoft samples: tables 5 → 147, views 0 → 79, routines 0 → 198 complete, refs 13.9% → 98.6%; live AdventureWorks 31/31 routines complete, refs 100% (devlog_407)
- [x] SQL Server canonical form (`migrate-validate::sqlserver`, registered dialect) passes the conformance kit on SQL Server 2022 (devlog_407)
- [x] ekos-lakehouse: `SqlServerSpec`, type map, `[[databases]]` provider, catalog, rights-based write check, seventh-digit measurement, SQL Server `CdcTarget`, LSN quiesce (devlog_407)
- [ ] `CHECK (c IN …)` value lists from SQL Server (stored as `OR` chains)
- [ ] SQL Server built-in function reference for lint L015
- [ ] `sqlcmd` variables (`$(Name)`) left in the text; T-SQL lowering (RFC 0164) not started
- [ ] `lakehouse install --source` for SQL Server; Windows/Entra logins for the lakehouse session


## RFC 0323 — MySQL and MariaDB in EKOS core (Phase 3 stage 3.0, 2026-12-17)

- [x] P3.A1 corpus and baseline: Dolibarr 24.0.4, Sakila, employees, `mysqldump` (MySQL 8.4, MariaDB 11.4); 801 of 56,752 Dolibarr statements rejected before (devlog_408)
- [x] P3.A2 scanner (`DELIMITER`, executable comments, backticks, backslash escapes) and measured rewrites; `mariadb` dialect; Dolibarr 0 rejected (devlog_408)
- [x] P3.A3 MySQL attributes on `Table` objects, `COMMENT` clauses as descriptions (devlog_408)
- [x] P3.A4 `crates/ddl-replay`: equal to `information_schema` after every statement on MySQL 8.4 and MariaDB 11.4 (random sequences, Sakila, Dolibarr install) (devlog_408)
- [x] P3.A5 stored programs, triggers, events into `ProcedureIr`; Sakila and dumps 36/36 routines at statement fidelity (devlog_408)
- [x] P3.A6 schema history: version-pair scripts, `CHANGE COLUMN`; Dolibarr 4,730 changes, 0 unrecognised (devlog_408)
- [x] P3.A7 live catalog `kind = "mysql"`: census = compiled on both servers; triggers/events reported as not visible without the privilege (devlog_408)
- [x] P3.A8 dialect facts verified live; `ekos sql check --database` probes on MySQL (devlog_408)
- [x] P3.A9 lakehouse source: canonical form passes the conformance kit on both servers; Sakila plan 16/16, reconcile 16/16 green with the control on MySQL and MariaDB (devlog_408)
- [ ] DDL replay on MySQL 8.0 and MariaDB 10.11; publish `ekos-ddl-replay` (and `ekos-mysqlpsm`) to crates.io for ekos-cdc
- [ ] TLS for the live MySQL connection; `performance_schema` usage statistics; `CHECK (c IN …)` lists
- [ ] `ALTER TABLE … PARTITION BY` and option-only `ALTER TABLE` through the grammar (5 named gaps)
- [ ] `sql_mode` per path (`ANSI_QUOTES`) for scripts on disk
- [ ] Dolibarr loaded into bronze and silver with scheduled loads (with RFC 0325's environment)

## RFC 0324 — PHP connector and structural analyzer (Phase 3 lane B, 2026-12-17)

- [x] P3.B1 no PHP support existed; parser chosen by measurement: `mago-syntax` 1.51 (pure Rust, MIT/Apache), Dolibarr 24.0.4 0 syntax errors (devlog_409)
- [x] P3.B2 `plugins/php` observer (`vendor/` skipped); registry rows and every touch point (identity, doc links, llm descriptions, docs-gen, reachability, `init --detect` / coverage) (devlog_409)
- [x] P3.B3 `PhpAnalyzerPass`: classes, interfaces, traits, enums, methods, functions, page scripts, signatures, PHPDoc, spans (devlog_409)
- [x] P3.B4 `use` resolution, `Extends` / `Implements` / `UsesTrait`, include `DependsOn` edges; PHP statements in `xref` (`php-sql`) (devlog_409)
- [x] P3.B5 SQL assembly: `$sql .=` chains, exclusive branches as alternatives, constants, `$this->prop` through ancestors, MySQL grammar, `ReadsFrom` / `WritesTo` / `DependsOn` at commit; Dolibarr 7,451 statements, 3.5 % unparsed (devlog_409)
- [x] P3.B6 Dolibarr application model (`$fields`, `$table_element`): 94 tables, 1,964 columns, `coverage: partial` (devlog_409)
- [x] P3.B7 corpus test with asserted counts, RFC results, docs (devlog_409)
- [ ] SQL built by helper methods one level deep; loops that build comma-first `SET` / `VALUES` lists (most of the remaining unparsed statements)
- [ ] A second PHP corpus of a different style (framework + ORM)
- [ ] Dolibarr module descriptors (`core/modules/mod*.class.php`) as table ownership facts

## RFC 0307 — Data Platform program, Phase 3 lane C: ekos-cdc with PostgreSQL (2026-12-17)

- [x] P3.2 spike: Supabase ETL's events lack each change's LSN; the protocol layer (`supabase/rust-postgres` `ce3e70c0`) chosen, decision G1 (devlog_410)
- [x] P3.4 RFC 0307 (accepted) with six contract findings (devlog_410)
- [x] P3.5 test bed (`compose/postgres.yaml`, PostgreSQL 16.6) and Debezium 3.7.1 goldens for 19 scenarios (devlog_410)
- [x] P3.6 streaming: slot and publication modes, source block, sequence = last commit LSN, offsets in Debezium's names, truncates, logical messages (devlog_410)
- [x] P3.7 snapshot inside the slot's exported snapshot, markers, hand-over at the consistent point (devlog_410)
- [x] P3.8 type map in every handling mode, defaults, replica identities, TOAST placeholder; 19/19 identical live, 18/18 golden in CI (devlog_410)
- [x] P3.9 preflight with the DBA script (generated columns per table, active slot not blocking), plan integration, quiet-slot keepalives (devlog_410)
- [x] P3.10 Debezium offset import verified; end to end on Pagila (PostgreSQL 18.6): 14 tables streamed, 16/16 reconciled green (iDempiere PostgreSQL test bed no longer present) (devlog_410)
- [ ] Batched-load throughput (12.6k vs Debezium's 16.0k events/s); heartbeat action query; pgvector types recorded against Debezium; partitions without `publish_via_partition_root`; `sslmode` beyond prefer; PostgreSQL 14/15/17 runs; Azure / RDS
- [ ] Phase 3 lanes A/B: RFC 0306 MySQL / MariaDB connector on the binlog (uses `ekos-ddl-replay`)

## RFC 0306 — Data Platform program, Phase 3 lanes A/B: ekos-cdc with MySQL and MariaDB (2026-12-18)

- [x] P3.1 spike: `mysql` 28 / `mysql_common` read the binlog; MariaDB's events parsed by the connector (devlog_411)
- [x] P3.3 RFC 0306 (accepted) with four contract findings (devlog_411)
- [x] P3.11 test beds (`compose/mysql.yaml` MySQL 8.4, `compose/mariadb.yaml` MariaDB 11.4) and Debezium 3.7.1 goldens for 16 scenarios on each (devlog_411)
- [x] P3.12 binlog streaming: offsets in Debezium's fields, mid-transaction resume, heartbeats on a quiet source (devlog_411)
- [x] P3.13 snapshot under a brief global read lock, Debezium's snapshot schema-change sequence (devlog_411)
- [x] P3.14 DDL through `ekos-ddl-replay` (pinned), schema history; model fixes `b'…'` defaults and `display_width` (devlog_411)
- [x] P3.15 type map in every handling mode, binary JSON as Debezium writes it; 16/16 live on MySQL, 16/16 on MariaDB; golden CI (devlog_411)
- [x] P3.16 preflight + Debezium offset import verified; performance at parity, 21–60 MiB vs ~1.2 GiB (devlog_411)
- [x] P3.17 lakehouse: Sakila 16/16 green on MySQL 8.4 and MariaDB 11.4 (devlog_411, lakehouse devlog_61)
- [ ] Compressed transactions, partial JSON, spatial / VECTOR columns, tagged GTIDs, GTID-based resume (failover), heartbeat v2, MySQL 5.7/8.0 and MariaDB 10.x runs, RDS / Azure
- [ ] RFC 0325 Dolibarr estate end to end (MySQL / MariaDB + PHP + CDC demo)

## RFC 0325 — the Dolibarr reference estate (2026-12-18, in progress)

- [x] P3.C1 environment: Dolibarr 24.0.4 + MySQL 8.4 (binlog), demo company, API key, activity generator (devlog_412)
- [x] P3.C2 compile: PHP + scripts + live catalog, 23,780 objects; PIPELINE_LOGIC_VERSION 12 (devlog_412)
- [x] P3.C3 estate docs, 552 pages; PHP writers in "Writers and readers" (devlog_412)
- [ ] P3.C4 review and sign-off by a person — drafted with evidence (`review/decisions.md`), apply script rehearsed; waiting for the person (devlog_414)
- [x] P3.C5 three mart requirements, one question answered (devlog_412)
- [x] P3.C6 extraction: cdc for 431 of 440 tables (devlog_412)
- [x] P3.C7 CDC bronze: 440/440 reconciled green, control fired on 249 (devlog_412)
- [x] P3.C8 silver: 440 models, 3,190 of 3,206 dbt nodes pass, 1 real data finding (devlog_412)
- [x] P3.C9 gold on DuckDB: three marts, every measure equal to silver (devlog_412)
- [x] P3.C10 Superset and Ask on a local model: answer, refusal → mart change → answer, refusal; dashboard trusted (devlog_413)
- [x] P3.C11 change scenario: extrafield → binlog DDL → `lakehouse sync` new_nullable_column applied (devlog_412)
- [x] P3.C12 `lakehouse trace` (RFC 0326) (devlog_413)
- [x] P3.C13 snapshot/restore rehearsed: 440/440 green after restore (devlog_413)
- [x] P3.C14 recording (16 steps, 13:11, with the publishing kit), article, docs page `docs/dolibarr.md` (devlog_415); publishing is the owner's
- [ ] ekos-cdc / lakehouse: a new column's first values are dropped until bronze has it — let `lakehouse sync` add the column to bronze of a `cdc` table, or make ekos-cdc stop or re-read instead of leaving values out (devlog_415)
- [ ] `lakehouse reload` accepts a `cdc` table, which has no load to run it: refuse it, or re-read the table; incremental snapshots on MySQL (devlog_415)
- [ ] `lakehouse reconcile` prints `control n/a (no rows)` for a diverged table that has rows (devlog_415)
- [ ] Ask / `ekos sql check`: a "this year" filter that reaches into last year passes every check (devlog_415)
- [ ] `lakehouse dashboards publish` on DuckDB gold; a persistent catalog for the sandbox stack
- [ ] Float-tolerant reconciliation of DOUBLE columns; gold proposal branch keyed by engine; joins through application-model keys

## RFC 0308–0311 — Phase 4, the native lakehouse engine (2026-12-19, RFCs accepted)

- [x] P4.1 iceberg-rust write path: 9 write cases equal in Trino and Spark, no fork; no equality deletes (devlog_416)
- [x] P4.2 SQL semantics: iDempiere silver 849/849, gold 4/4, load expressions 849/849; 27 of 53 probes differ (devlog_416)
- [x] P4.3 silver runner: own runner (dbt v2 cannot target DataFusion; with DuckDB it fails on rebuild) (devlog_416)
- [x] P4.4 RFCs 0308–0311 written
- [x] RFC 0308–0311 accepted by the owner; `ekos-lake` is a separate binary (2026-12-19)
- [x] P4.5 `lakehouse-engine`, `ekos-lake query`, `NativeReader`; DataFusion's canonical form passes the conformance kit (lakehouse devlog_64)
- [x] ekos-cdc `cdc-read`: one table streamed, five databases; snapshot memory bounded (11.7 GB → 102 MB), conformance green on all five (ekos-cdc ba81f8c)
- [x] P4.6 the dialect (`lake-sql`) and the engine's Trino functions; 199 recorded probes (lakehouse devlog_65)
- [ ] `sqlgen` / `ekos sql check` in the native dialect; `ekos_sum` per group is row by row (no `GroupsAccumulator`): measure in P4.23
- [x] P4.7 `ekos-lake load`: full and watermark loads from the plan; iDempiere on Oracle 849 of 849 tables equal to Trino's bronze (lakehouse devlog_66)
- [x] P4.9 schema evolution: added, widened and renamed columns; a full load's columns in the same snapshot
- [x] P4.8 deletes and reconciliation on the native engine, with the mass-delete guard; Pagila on PostgreSQL 16 of 16 green (lakehouse devlog_67)
- [x] P4.14 `ekos-lake serve`: PostgreSQL wire, sign-in, roles, limits; Superset, JDBC, psql (lakehouse devlog_68) — release step 1's engine work is done
- [ ] Report upstream: iceberg-datafusion casts in pushdown, DataFusion decimal cast in comparison, pgwire cancel key
- [ ] The Trino profile's `deletes.sql` (key-set tables) has no mass-delete guard: route it through `lakehouse deletes` too
- [x] P4.10–P4.13 `ekos-lake maintain`, `build`, `translate`; silver in the native dialect; iDempiere 849/849, dbt's manifest ids (lakehouse devlog_69)
- [x] P4.15 Arrow Flight SQL beside the PostgreSQL protocol; ADBC and JDBC drivers tried
- [ ] The native dialect for the Pentaho and Talend corpora (8,077 of 11,772 queries), then their verification runs on `ekos-lake build` (RFC 0310 §5)
- [ ] Report upstream too: sqlparser `IS DISTINCT FROM` precedence; dbt-trino history times outside UTC
- [x] P4.18 `lakehouse load | build | maintain`, the native Dagster code, plans without Trino (lakehouse devlog_70)
- [x] P4.19 `engine = "native"` and `lakehouse switch native|trino` with a dry run (lakehouse devlog_71)
- [x] P4.16, P4.17 Lakekeeper and RustFS in a compose file, embedded catalogs, `lakehouse catalog move` (lakehouse devlog_72)
- [x] P4.20 image, Helm chart, static binaries, `install --engine native`; `abfss://` and `gs://` (lakehouse devlog_73)
- [x] `abfss://` against a real account, by key and by SAS token (created for the test and deleted, 2026-12-20)
- [ ] Azure by managed or workload identity, and the chart there
- [ ] Publish: the native image on ghcr.io, an ekos-lakehouse release with `ekos-lake` in it
- [ ] The Trino profile: the run that finds a new source table fails in silver and passes the next time (dbt builds what the run did not select)
- [ ] PostgreSQL `timetz` and `bit`: no comparison runs, on either engine; `bit(n)` arrives from Trino as a boolean
- [x] `lakehouse cdc run` on the native profile without Trino; MySQL's spatial types read as bytes (lakehouse devlog_74)
- [ ] ekos-cdc has no reader for Oracle's `ROWID`, `UROWID`, `XMLTYPE`
- [x] P4.21 equivalence harness (`tools/equivalence`) and P4.22 runs: Pagila, LedgerSMB, iDempiere on PostgreSQL (full and incremental) and Oracle, Dolibarr with ekos-cdc, equal apart from listed differences; 5 bugs fixed on the way (lakehouse devlog_74)
- [ ] Reviewer names on the accepted differences (the owner's)
- [x] P4.23 measurements, both profiles on one host: iDempiere first build 7 min 34 s / 3.8 GB against 2 h 53 min / 6.8 GB; idle 0.8 against 3.6 GB; cold start 1 s against 18 s; TPC-H SF1 22 of 22 agree (lakehouse devlog_75)
- [ ] Native writer: parquet-rs files ~14 % larger than Trino's (both ZSTD); maintenance leaves more small files
- [ ] `generate` after a namespace-prefix change leaves approved marts naming the old silver schema
- [x] P4.24 migration guide (`docs/migrating-to-native.md`), Dolibarr demo re-recorded on the native stack (lakehouse devlog_76; kit unpublished)
- [ ] DBeaver itself against the endpoint (its queries and JDBC driver were tried)

## Phase 7, EKOS Studio (plan `~/Pictures/EKOS Studio Phase 7 plan.md`, 2026-12-23; RFCs to be 0319 and 0320)

Spike notes: `docs/plans/ekos-studio-spikes.md`.

- [x] P7.1 fork audit: one upstream file changed (`superset/initialization/__init__.py`, seven lines registering the API and view), removable through `FLASK_APP_MUTATOR`; 2,474 lines of EKOS package; every Superset internal it imports exists in 6.1.0
- [x] P7.2 extension spike: on upstream `master` (`apache/superset:master`, 52aab02) a built extension (`spikes/studio-extension/`) rendered a banner in `dashboard.panel` and a panel in `explore.panel`, and its backend route called EKOS's MCP as the signed-in person; the fork's tests 182 passed on `master` too. No release has those slots (6.1.0, 7.0.0rc3: SQL Lab only)
- [ ] Upstream issue (owner's, an outward act): `superset-extensions-cli`'s template hard-codes `publicPath: /api/v1/extensions/…`, so an extension's chunks 404 under `SUPERSET_APP_ROOT`; `"auto"` fixes it
- [x] P7.3 upgrade spike: a copy of the Dolibarr BI metadata, 4.1.1 → 6.1.0 with the official image: 18 revisions, every EKOS object unchanged and rendering; EKOS's package registered from configuration only; fork tests 182 passed, 1 skipped on both 4.1.1 and 6.1.0
- [x] P7.4 framing spike (Chromium): a cross-origin frame is refused (`X-Frame-Options: SAMEORIGIN`, `SameSite=Lax`); behind a same-origin proxy with `SUPERSET_APP_ROOT=/bi` one sign-in frames the dashboard with its charts and the extension's banner
- [ ] P7.4 follow-up: the Windows (WebView2) and macOS (WKWebView) desktop webviews, and WebKitGTK in the desktop app (need those systems)
- [x] P7.5 RFC 0319 (Superset integration, fork policy) and RFC 0320 (shell, identity, install, upgrade) written, **proposed** 2026-12-23; waiting for the owner's acceptance and decisions S1–S9 (proposals in each RFC's §3: 6.1.0 now and the first release with the dashboard slots later, no fork, Superset trusting the console's `/bi/` proxy instead of a second sign-in, Superset on a laptop by container)
- [x] P7.6 (mostly): `alexeyban/ekos-superset` branch `studio` is no fork — package `ekos_superset` on unmodified `apache/superset:6.1.0`, registered by `FLASK_APP_MUTATOR`; `scripts/check-no-patches.sh` (2,425 files identical, planted change caught); 190 tests in the image; CI image `ghcr.io/alexeyban/ekos-superset:6.1.0-ekos.25`; Dolibarr metadata copy upgraded, dashboard + Ask page checked in a browser (devlog_431)
- [x] P7.6 owner's acts (confirmed 2026-12-23): `studio` is the default branch; the live Dolibarr BI stack is on 6.1.0 (backup, migration, content identical); the Azure demo no longer exists (no resource group), so there is nothing to upgrade
- [x] P7.7 Ask live on 6.1.0 (Dolibarr, local Ollama): answer, dashboard with "From EKOS", clarification instead of a guess, a DELETE stopped; CSP nonce fix; `EKOS_AI_DASHBOARD_MODE=auto` (default: terms through Trino where EKOS lists gold marts, else checked SQL); image `6.1.0-ekos.29` (RFC 0319 §9.2)
- [ ] ekos-lakehouse: `ekos_dashboard_compile` for gold marts on DuckDB (RFC 0259) — compile for the engine the BI reads, and reconcile with a silver it can reach; until then `auto` keeps DuckDB estates on checked SQL
- [ ] Upstream issue (owner's): Superset 6.1's login page posts to `/superset/log/` before sign-in and leaves "Access is Denied" queued for the next server-rendered page
- [x] P7.8 dataset sync: `lakehouse dashboards datasets` (ekos-lakehouse 6008e48, devlog_81) — each gold mart's Superset dataset with description, column descriptions, metrics for measures that roll up, owners and certification from ekos-govern; a second run writes nothing, drift on EKOS's fields is put back, a person's metric/certification kept. Live on Dolibarr (6.1.0): 3 datasets, second run unchanged, a hand edit put back (RFC 0319 §9.3)
- [ ] P7.8 owners on the live estate: the Dolibarr estate has no data products, so no owner to write — naming a product owner is the owner's act (`ekos govern product …`)
- [x] P7.9 lineage page and glossary in context: `lakehouse trace --superset-chart`, `lakehouse dashboards charts`, console page "Where a number comes from" (`…/x/lakehouse/trace?superset-chart=<id>`; extension pages take selections from the URL), `publish-health` keeps a trace link in each chart's description (`console-trace-url`), approved terms lead dataset/column descriptions as `[Term]` (ekos-lakehouse 9a1948f, devlog_82). Live: all three Dolibarr demo charts reach source column and PHP writers (RFC 0319 §9.4)
- [ ] P7.9 glossary on the live estate: no approved term is linked to a gold column yet (approving is the owner's act)
- [x] P7.10 Superset assets in the ledger: `dashboards sync` records every dashboard/chart (`LakehouseDashboard`/`LakehouseChart`, `ReadsFrom`/`FeedsInto`), ekos-govern assets `dashboard`/`chart` in layer `bi` (EKOS f849c567, ekos-lakehouse 99e339c). Live: a hand-made dashboard in catalog search and downstream lineage; removal leaves the catalog (RFC 0319 §9.5)
- [ ] Lineage from a live source table hits the 400-node cap through the code that writes it before reaching BI (seen in P7.10)
- [x] P7.11 dashboard change from the dashboard: header link `console-change-url`, console page "Change a dashboard", `--superset-dashboard` on change/versions/branches, `lakehouse dashboards list`; a no-op change now publishes nothing (ekos-lakehouse 748f2a6, devlog_84). Live: a change in words by a second person reached review with an open merge request (RFC 0319 §9.6)
- [ ] ekos-lakehouse: the dashboard review's row preview (and terms dashboards) on DuckDB gold — today it reads through Trino
- [x] P7.12 Superset's MCP behind the gateway: `superset_<tool>`, 15 read / 9 write tools by fixed list, writes per workspace switch (off; `PUT /api/workspaces/<id>/superset-mcp`), query allowance; ekos-superset image with fastmcp (00b2c96). Live: a read tool answered through the gateway; writes refused until on (RFC 0319 §9.7)
- [ ] P7.12 identity (owner accepted the service user on 6.1.0, 2026-12-24): Superset 6.1.0 runs every MCP tool as `MCP_DEV_USERNAME` (the JWT is checked but never mapped to a user); move to the release that resolves the JWT user (upstream `master` does) and drop the service user
- [x] P7.13 modules in the menu: `ConsolePage.module` + `.health`, `GET /api/workspaces/<id>/modules`, the sidebar grouped by module; ekos-lakehouse Capture page (`lakehouse cdc overview|health`, preflight kept). Live: Dolibarr shows Capture with lag, idemsales (no ekos-cdc) none (RFC 0320 §9.1)
- [x] P7.13 rest, Flow page: `lakehouse graph show | runs | health` and a Flow page in module `flow` (ekos-lakehouse 760dea0)
- [ ] P7.13 rest: capture start/stop through ekos-flow; the menu reading the set's manifest (today `studio status` reads it, the menu reads pages + health)
- [x] P7.14 the /bi/ proxy and one sign-in: console route `/bi` (people only, `X-EKOS-*` stripped and set, no console credentials forwarded, only `ekos_bi_*` cookies back, session bound to its person), shared secret checked by ekos-superset `EkosProxyUser`, groups → roles by `EkosSecurityManager` (aa07c8d). Live: one sign-in reached a framed dashboard; sign-out closes /bi/; a forged header without the secret is no one (RFC 0320 §9.2)
- [ ] Upstream issues (owner's): Superset 6.1 under SUPERSET_APP_ROOT requests the logo at `/bi/bi/static/…`; `RECAPTCHA_PUBLIC_KEY` KeyError with `AUTH_USER_REGISTRATION` and no recaptcha
- [ ] P7.14 rest: Dex end-to-end with the BI module (`deploy/e2e/run.sh`)
- [x] P7.15 policies to Superset: one enforcement point (the endpoint), Superset as the person's role, `ekos:` roles synced with drift put back. Live: a column hashed for an analyst and clear for a steward, at the endpoint and in Superset (RFC 0320 §9.3)
- [x] P7.16 framing and deep links: BI page `/w/<id>/bi?path=/bi/…`, `Column::link`, `lakehouse marts dashboards`, health header links back to marts (`console-pages-url`), product pages list and embed their dashboards, same-origin links in the frame open in the console. Live on Dolibarr both ways (RFC 0320 §9.4)
- [x] P7.17 palette search across modules: Catalog and Charts groups; a chart's search text holds what it reads (INDEX_VERSION 20). Live: a mart's name found its table, product, mart, model and chart (RFC 0320 §9.5)
- [x] P7.18 set manifest `crates/cli/studio/studio-set.toml` (2026.12-rc1, candidate) and `ekos studio init | up | status | doctor`. Live: fresh home → every module healthy (RFC 0320 §9.6)
- [x] P7.18 rest, the mechanism: a checksum per release target (`sha256_targets`, `host_target`), `scripts/studio-set-checksums.sh` (run on 1.9.0: six checksums); PostgreSQL was already pinned; `SHA256SUMS` no longer carries CR LF (RFC 0320 §4.4.1, §9.12)
- [ ] P7.18 rest: publish the set as a file of the release — waits for an ekos-cdc release, the next ekos-lakehouse release (0.2.0 predates the Studio pages) and the EKOS release that reads `sha256_targets`; skip rewriting an unchanged `bi_url`
- [x] P7.19 compose and Helm from the set: `studio_deploy` (compose + Helm values, golden files in `deploy/studio/`, CI renders and validates), one PostgreSQL (schemas `superset`, `flow`), secrets as files, Studio Services cluster-only; `init --target server|kubernetes`. Live: compose up → healthy in 58 s (RFC 0320 §9.7)
- [ ] P7.19 rest: the console's own database in PostgreSQL (models.py is SQLite only); a lakehouse image so a server serves lakehouse/flow/capture; EKOS 1.9.0 is published (2026-12-25); its image digest goes into the published set, never the built-in one (RFC 0320 §4.4.1)
- [x] P7.20 `ekos studio backup | restore | upgrade` (§4.6 order, checksums, install files kept, rollback; `--rehearse-rollback`). Live: rc0 (.31) → rc1 (.32), restore, a rollback on purpose, metadata kept (RFC 0320 §9.8)
- [ ] P7.20 rest: upgrade from two real earlier sets once they exist; a server's upgrade live (tests cover it)
- [ ] CI: a macOS job GitHub never starts (runner capacity) marks the run failed although `continue-on-error`
- [x] P7.21 `ekos studio down`; `up` without a container runtime starts Studio without BI; the framed dashboard in WebKitGTK 2.52.6 (offscreen, the app's Linux engine) (RFC 0320 §9.9)
- [ ] P7.21 rest: the desktop app's `studio up | down` (written in `desktop/src-tauri/src/ekos.rs`, not committed): build and test it where WebKitGTK's -dev packages are installed; WebView2 and WKWebView on their machines
- [x] P7.22 Azure module `studio = true` on AKS (chart's Studio part, generated secrets, `studio.secrets` in the chart); files only (RFC 0320 §9.10)
- [ ] P7.22 rest: Studio on Container Apps and on a VM; deploy the offer (owner's approval)
- [x] P7.24 footprint on a laptop (cold 36 s, warm 7.8 s, console 141 MiB, Superset 235 MiB idle) and `docs/studio.md` (RFC 0320 §9.11)
- [x] Desktop app starts/stops through `ekos studio up|down` (89ba9204, built in a container; devlog_443)
- [x] v1.9.0 (2026-12-25): released (devlog_443)
- [ ] P7.23 section-7 run from the published installer on three targets; P7.24 rest: pipeline-run memory, Trino profile, the final demo video; pin the set to 1.9.0 and publish it

## Development and documentation plan (2026-12-23, `~/Pictures/EKOS development and documentation plan.md`)

Documentation (ekos.dev, site repository e36fec9, 02969e3, 2d71d1f; **deployed 2026-12-23** at the owner's word):

- [x] `/docs/lakehouse/compatibility`: every construct, type, package kind and source the native engine refuses, from `lake-sql`'s whitelist; the two upstream faults (iceberg-datafusion 0.11, DataFusion 54.2) with "not reported yet"; 8,077 of 11,772 stated as rewrite coverage, not correctness (devlog_430)
- [x] `/docs/reference/support-matrix`: source × EKOS / EKOS Lakehouse / ekos-cdc, each cell checked against the release tags (EKOS v1.8.3, Lakehouse 0.2.0, ekos-cdc none)
- [x] `/docs/lakehouse/` native-engine, migrating-to-native, equivalence, sql-endpoint, runbook, troubleshooting; `/docs/cdc/` configuration, operations, migrating-from-debezium (with limits)
- [x] Guides: PHP applications, MySQL and MariaDB, data-project documentation, web console, desktop app
- [x] "On `main`" corrected for EKOS Lakehouse features released in 0.2.0 (guides, Databases page); `ns/` vocabulary synced (OpenLineageRun)
- [ ] Governance catalog page: with the EKOS release that carries it
- [x] Deploy the site (`./deploy.sh`), at the owner's word (2026-12-23)

Development:

- [x] 1. PII name rule: `ssn`/`dob` at a word edge, camelCase split (`common/src/pii.rs`): `CustomerSSN`, `EMPLOYEESSN`, `SSNNUMBER`, `PATIENTDOB`, `ssn1` classified, `ss_net_profit` not; 1.9.0 measured writing such bounds on PostgreSQL (v1.9.1, devlog_447)
- [ ] 1a. PII name rule: `ShipAddress` is labelled an IP address (`ipaddr` in `shipaddress`); a lower-cased camelCase name with the fragment in a middle word (`customerssnhash`) is not matched
- [ ] 2. Equivalence in CI on Pagila; every estate before a release (ekos-lakehouse `tools/equivalence`)
- [ ] 3. Differential query test, Trino against native: casts and `NOT (… AND …)` filters over real tables (the two lost-row cases)
- [x] 4. Upstream faults: all three already reported and fixed upstream — DataFusion #23095 (released in 56.0.0), apache/datafusion-iceberg #36 (casts) and #44 (`NOT (… AND …)`) on `main`, unreleased (0.12.0: #85). Nothing filed (duplicates); links on the compatibility page and in `session.rs` / `casts.rs` (lakehouse 4173baf)
- [ ] 4a. Move ekos-lake to DataFusion 56 + datafusion-iceberg 0.12 when 0.12 is released (the crate moved from apache/iceberg-rust to apache/datafusion-iceberg after 0.11.0), then drop both workarounds
- [ ] 5. A command listing unsupported constructs per package before `lakehouse switch native`
- [ ] 6. `parse_datetime`, arrays and `UNNEST` in `lake-sql`, then re-measure the corpus figure
- [ ] 7. Release EKOS (changelog), tag ekos-cdc 0.1.0, publish the `ekos-lake` image (the owner's)
- [x] 8. ekos-lakehouse README: `ekos-lakehouse lakehouse catalog move --to …` (lakehouse 023d87b; the old form fails to parse)
- [ ] 9. Reviewer names on the accepted differences (the owner's: never filled by a program)

## RFC 0315–0318 — Phase 6, ekos-govern, the governance catalog (2026-12-22, RFCs accepted)

- [x] P6.1 inventory against the iDempiere and Dolibarr ledgers, from code (`docs/plans/ekos-govern-inventory.md`): glossary 0 items, PII 195/139 proposals all by column name and undecided, no owner, no sign-off; lakehouse-docs holds classification, 16,272 DQ rules and design-time OpenLineage as files
- [x] P6.2 Purview: retirement read from Microsoft's pages (no new accounts; support ends 12 Nov 2027); export paths per content kind (`docs/plans/ekos-govern-purview.md`); not tested on an account (none can be created)
- [x] P6.3 RFC 0315 (assets, domains, scans; decisions G1–G12), 0316 (glossary, labels, propagation, SKOS, Purview import), 0317 (lineage, OpenLineage, publishing), 0318 (rules, scores, products, policies, requests, health): proposed
- [x] RFC 0315–0318 accepted by the owner (2026-12-22); G9: all open source
- [ ] P6.2 follow-up: the owner has no Purview account (2026-12-22) — the import is tested on fixtures from Microsoft's documented schemas; confirm on a customer's export when one is offered
- [x] `[semantics]` switched on and compiled on both estates (owner's consent, 2026-12-22): Dolibarr 322 concepts → 322 glossary drafts, iDempiere 218 → 218; iDempiere resolve passed with `--force` over the `dual` view/table conflict as on 2026-11-08 (devlog_419 addendum)
- [x] P6.4 asset view, ids, facets, `Govern*` registry rows, `ekos-read` tools — crate `govern`, `ekos govern search|asset`, MCP `ekos_govern_search|asset` (scope-refused for now: review state is a file); iDempiere 13,836 assets, Dolibarr 22,036; cached index 1.7 s / 0.9 s (devlog_417)
- [ ] P6.4 follow-up: a scope-aware page (review items filtered to the reader's scope), then move the two tools to `SCOPED_TOOLS`
- [ ] P6.4 findings for EKOS analyzers: Dolibarr `install/pgsql/functions/*.sql` labelled `language: mysql`; a trigger's `DependsOn` resolves to the dbt source of its table's name
- [x] P6.5 domains, owners, membership proposals — `ekos govern domain list|suggest|add|remove|confirm` (confirm human-only, owners only, bound to a digest of rules + owners), `--domain` search filter, page facet; suggestions Dolibarr 86 / iDempiere 29 (devlog_418)
- [ ] P6.5 follow-up: import `[[owners]]` from `lakehouse-docs.toml` into domains; lakehouse-docs RACI pages read domains (G11)
- [x] P6.6 glossary slice 1: terms, versions, links, approval bound to a digest (human-only, owner or domain owner), impact through lineage, drafts from business meanings, page facet (devlog_419)
- [ ] P6.6 slice 2: drafts from requirement terms and application labels (`AD_Element`); the review `glossary` subject on terms with sign-off per domain; cache `term propose` (85 s Dolibarr, 195 s iDempiere, debug)
- [x] P6.7 labels slice 1: taxonomy (= the PII classes, tested), evidence from the PII review, conservative application, propagation source → bronze → silver → gold with exceptions (review mask, a person's downgrade), human-only confirm/downgrade, random-graph property test; PII name rules fixed (`email_address`, `ss_net_profit`) (devlog_420)
- [ ] P6.7 slice 2: data-pattern and code evidence (profiles never run on the estates), project taxonomy file, review subject `pii` → `labels`, downstream masking for undecided labels
- [x] P6.8 slice 1: rules = the pipeline's dbt tests and reconciliations (active), results from run and reconciliation facts (matched on table **and** layer), severity-weighted scores with the unverified and no-rules gates, bands, domain roll-up, trend; `ekos govern quality`, page facet; P6.4 fix: a dbt source naming a model is that model (Dolibarr 1,323 → 883 tables) (devlog_421)
- [ ] P6.8 slice 2: steward rules (`govern/rules/*.yaml`, pattern/range/freshness/sql) compiled by `lakehouse generate`, owner approval (human-only); per-test result facts from `run_results.json` (lakehouse `record_dbt_results`); `DQ-nnn` ids (G11); thresholds per domain + critical data elements; alerts (scenario 4)
- [x] P6.9 slice 1: data products drafted from approved mart specifications (purpose, gold contents with roles, reads, both approvals, quality, observed freshness), owner-only human-only publication bound to a digest; `ekos govern product list|show|add|publish` (devlog_422)
- [ ] P6.9 slice 2: DCAT + ODCS data-contract exports (byte-identical), dashboards in contents, measure definitions (front matter keeps no maps), stated freshness from the plan's schedule (lakehouse fact)
- [x] P6.10 slice 1: one search over assets, terms and products — names + BM25 over descriptions/terms/synonyms/labels, RRF, exact name first, plural fold; filters type/system/layer/domain/label/owner/quality/state; iDempiere search step p50 120 ms, p95 150 ms (release) (devlog_423)
- [ ] P6.10 slice 2: a vector signal (entries need embeddings); the MCP server and console hold the catalog and its BM25 index (a CLI call is 2.3 s, mostly opening the ledger)
- [x] P6.11 slice 1: console Catalog — home (`ekos govern home`, one ledger read), search with filters in the address bar, asset page with every built facet; P6.8 fix: a re-declared dbt source never becomes the model asset's object (devlog_424)
- [ ] P6.11 slice 2: recently changed assets and the reader's own queue on the home; hold the catalog open between requests
- [x] P6.12 slice 1: console Glossary — list with filters, proposals on request (added as drafts with their meaning), term page with changes since approval, deciders, impact, versions; edit (`operate`), approve/deprecate (`review`, human-only); a proposal drafted under another name is matched by source (devlog_425)
- [ ] P6.12 slice 2: a glossary review subject (accept, rename, reject) so terms are part of step 3's sign-off; cache `term propose` (48.7 s on iDempiere); parent as a link to the parent term; term hierarchy view
- [x] P6.13 slice 1: reader's lineage — `ekos govern lineage` / MCP `ekos_govern_lineage` / console page; table level over compiled edges (data-flow oriented, source+script twins folded, statements as their routine, trigger attachments skipped, by-name matches marked), column level over bronze copies + dbt column lineage; labels and own quality band per node; `outside_kinds`; 400-node cap (devlog_426)
- [ ] P6.13 slice 2: measures and charts from ekos-lakehouse (`lakehouse trace`) as the right-hand end; unresolved references (RFC 0233) as open ends; `TransformNode`s (98 reads of iDempiere `c_invoice`) as nodes; a column filter for wide tables; the RFC's `SCOPED_TOOLS` once the review state is scope-aware
- [ ] Compile side (found by P6.13): a trigger is linked by name to every same-named table — Dolibarr `update_customer_modtime` DependsOn the bronze dbt source and an iceberg-qualified script name as well as `llx_societe` (procedure/trigger name resolution, RFC 0163/0233)
- [x] P6.14 slice 1: estate health (`ekos govern health`, crate `govern::health`: seven lists per domain, counts computed with their lists, coverage, estate-wide open conflicts and stale sign-offs, an action per item); console Quality, Data products (edit `operate`, publish `review`, owner only) and Estate health pages (label confirm/downgrade `review`, domain owner/rule `admin`); Dolibarr 4,467 unowned = domain list's unassigned, 289 labels to confirm = label list (devlog_427)
- [ ] P6.14 slice 2: the rule editor (needs P6.8 slice 2's steward rules); questions and conflicts per domain; a description action for undescribed columns (annotations, RFC 0247); undescribed counted once per meaning, not per bronze/silver copy
- [ ] P6.7 finding (P6.14): Dolibarr `account_number` columns of accounting tables labelled `bank_account` by column name — ledger codes, not bank accounts; a name rule to narrow
- [x] P6.15 slice 1: policies (RFC 0318 §5 YAML or flags; target product/asset/label/domain, grantee group/role/person, row filter parsed and checked against the table's columns, masks, min group size, expiry), owner writes, second person approves (nobody who wrote since the last approval, bound to a digest), owner withdraws with reason; requests (purpose, 1–365 days, decided by the target's owner, never the requester; approval writes a time-bound grant authored by the requester); audit view from the ledger's versions; `ekos govern policy|request|audit`, console pages; all said to be not enforced (devlog_428)
- [ ] P6.15 slice 2: enforcement is P6.17 (compiler, endpoint roles, row filters, masks, `min_group_size`, access-decision audit facts); expiry notifications; a person's own requests on the catalog home; removing a mask in an edit (masks are added or changed today); policy conflicts (two policies on one target with different masks)
- [x] P6.16 slice 1, OpenLineage in: `ekos import openlineage` + console `POST /api/openlineage/<tenant>/<project>` (operate, rate-limited, ≤ 1 MiB); events redacted, only names and counts kept (dropped facets named, planted values tested); one `OpenLineageRun` per run; datasets matched to one asset or external (`Layer::External`); imported edges on the lineage page at table and column level, contradictions with compiled edges listed; Catalog → OpenLineage runs (devlog_429)
- [ ] P6.16 slice 2, OpenLineage out: ekos-flow step events (START/terminal, input/output datasets, `columnLineage`, quality assertions) and ekos-cdc (a running job per source, dataset versions per snapshot); HTTP transport with a spool, file per run; events validated against the pinned OpenLineage JSON schema; contradictions as RFC 0172 conflicts in the ledger (today listed on the page only)
- [x] P6.17 first slice: policy compiler (`ekos_govern::compile`, `ekos govern policy compile`), row filters and column masks at the SQL endpoint (`lakehouse policies compile`, `[endpoint] policies`), deny by default for labelled columns (RFC 0318 §10.1)
- [ ] P6.17 rest: `min_group_size`; an audit fact per access decision; the gold publication check; product tables invisible without a grant; expiry notifications
- [x] P6.18 first slice: Superset reads the endpoint as the person's role (ekos-superset `endpoint_user`); `lakehouse dashboards access` keeps `ekos:<group>` roles, drift put back
- [ ] P6.19 SKOS, DCAT, data contracts
- [ ] P6.20 Purview import
- [ ] P6.21 publishing to OpenMetadata or DataHub (one-day check first)
- [ ] P6.22 scheduled rescans and quality runs
- [ ] P6.23 the twelve steward scenarios on iDempiere and Dolibarr (scenarios 1, 5, 9 need approvals a person makes)
- [ ] P6.24 docs, demo, release

## RFC 0312–0314 — Phase 5, ekos-flow, the orchestrator (2026-12-22, RFCs accepted)

- [x] P5.1 build or adopt: rivers, swale, ironflow, servo/arco read from source (not run: building them runs third-party build scripts); proposed F1 own core (lakehouse `spikes/flow`)
- [x] P5.2 state model: events fold to state, intent before start, recovery through the executor, writes fenced by epoch and by compare-and-append; 3,000 simulated seeds and 40 real-process seeds (360 schedulers SIGKILLed) hold every invariant; each check fails on a planted fault (lakehouse `spikes/flow`, devlog_77)
- [x] P5.3 RFC 0312 (core), 0313 (workflows and editor), 0314 (Python steps, Dagster and Airflow wrapping): proposed
- [x] RFC 0312–0314 accepted by the owner (2026-12-22)
- [x] P5.1 follow-up: the iDempiere graph (1,702 assets) run on rivers 0.7.2: ~20 s per run; resume after SIGKILL re-ran 249–735 finished steps (completions queued in memory); embedded store single-process. F1 stands (lakehouse `spikes/flow/rivers`, devlog_78)
- [ ] P5.1 follow-up: swale not run (consent covered rivers only)
- [x] P5.4 crates `flow-core`, `flow-exec`, binary `ekos-flow` (`serve`, `run`, `status`); state store on SQLite and PostgreSQL with a run-request inbox; lease; incremental fold; batch decisions (iDempiere 1,702 steps scheduled in 0.07 s); property test 3,000 seeds incl. torn plans, kill test 40×40 (lakehouse 1d664ae, devlog_79)
- [x] P5.5 graph from the repository at a commit; graph diff; ledger lineage cross-check — `flow-graph` + `lakehouse graph check`; dbt reader moved to `lake-project` (structure mode); 142 of 144 local pipeline repositories build a graph; iDempiere 861/861 and Dolibarr 447/447 edges agree with the compiled lineage (lakehouse 1357474, devlog_80)
- [ ] RFC 0117 follow-up, found by P5.5's cross-check: the dbt analyzer does not read snapshots (54 edges missing on the Pentaho → Iceberg demo, 1 on the lakehouse-docs fixture)
- [ ] RFC 0117 follow-up, found by P5.5's cross-check: the dbt analyzer compiles models with `enabled=false` and their edges (102 on the Pentaho → Iceberg demo); dbt builds none of them
- [ ] P5.6 planner: closure, pauses from `.lakehouse/status.json`, pools, priorities, batch decisions
- [ ] P5.7 cron with time zones, missed ticks once; manual runs and backfill
- [ ] P5.8 freshness policies and sensors
- [ ] P5.9 recovery in the product: the spike's property and kill tests in CI
- [ ] P5.10 local executor and the built-in step kinds on both engine profiles
- [ ] P5.11 CDC services as supervised assets
- [ ] P5.12 run facts at step end; pause and resume with proposals; dashboard health and `publish-health`
- [ ] P5.13 `orchestrator = "flow"` profile; `lakehouse run` and the console button
- [ ] P5.14 container, Kubernetes and serverless executors
- [ ] P5.15 `sql`, `command` and `python` steps; the Python SDK
- [ ] P5.16 Dagster and Airflow wrapping
- [ ] P5.17 OpenTelemetry and OpenLineage
- [ ] P5.18 HTTP API and console pages
- [ ] P5.19 workflow files: parser, validation, default workflow, joins, conditions, approvals
- [ ] P5.20 the visual editor (React Flow)
- [ ] P5.21 conformance against Dagster on iDempiere and Dolibarr
- [ ] P5.22 failure and recovery suite; a week of simulated schedule
- [ ] P5.23 measurements, docs, migration guide, demo

## Phase 8, the distributed engine profile (plan `~/Pictures/Distributed engine profile Phase 8 plan.md`, 2026-12-23; RFC 0327 draft, RFC 0328 to come)

Stage A (one host, three containers) is done: evidence in ekos-lakehouse `spikes/distributed` (`README.md`, `FINDINGS.md`), devlog_445. After it the lane returns to Oracle CDC; stages B to D are scheduled between CDC milestones.

- [x] P8.1 bring-up: Ballista 56.0.0 (Compose) and Sail 0.8.0 (kind, three nodes) over Lakekeeper and RustFS; versions pinned, manual steps listed
- [x] P8.2, stage A: the iDempiere demo's 853 native-profile models on both; upstream Ballista 848 as written, Sail 0 (quoted names); Ballista 54.1.0 built with `lakehouse-engine`'s functions 853 as written, rows equal, V1–V3 853 of 853, planted change 468 of 468
- [x] P8.3, stage A: one Iceberg table per engine (Sail through the REST catalog; Ballista by "cluster computes, client commits"), read back by iceberg-rust, pyiceberg and the other cluster
- [x] P8.4, stage A: TPC-H scale factor 10, 22 of 22 on both, 21 answers equal (query 1: last digit of two decimal averages)
- [x] P8.5, stage A: `FINDINGS.md` with a go-on for both; RFC 0327 (`distributed` profile) drafted
- [x] Article 1 and the demo video, "first run": drafted and recorded 2026-12-25, **not published** — article `~/PycharmProjects/ekos-article-distributed-first-run.md` (+ `-teaser.md`); video `~/PycharmProjects/ekos-distributed-demo/video/` (8 min 28 s, `.srt`, thumbnail, `descriptions.md`) and `short/video/` (1 min 12 s)
- [ ] P8.2 rest: the generated dbt tests on a cluster; V1–V3 on Sail (needs a canonical form for Spark SQL)
- [ ] P8.3 in full (stage B): the matrix, delete files in the executors, two writers, a killed executor, Trino as reader
- [ ] P8.4 in full (stage C): three machines, scale factor 100, four configurations, `native` and `trino` as base lines
- [ ] P8.5 rest: RFC 0327 accepted or refused after stages B and C; RFC 0328 (Spark SQL source dialect)
- [ ] P8.6–P8.10 the profile; P8.11–P8.14 the Spark SQL dialect; P8.15 the full demo

## Demo video "One number" (plan `~/Pictures/ekos-one-number-video-plan.md`; devlog_446)

- [x] V1–V10: recorded 2026-12-26 on the Dolibarr estate with EKOS Witness; animated cut 6 min 5 s, plain cut, 67 s trailer, thumbnail, descriptions, evidence bundle in `~/PycharmProjects/ekos-one-number/video/` — **not published**
- [ ] Owner: watch it and give timestamps for scenes to redo; publish
- [x] ekos-superset: `6af273b772` + `63de53c48f` (the dashboard link too) pushed, image `6.1.0-ekos.33` published and pinned; `scripts/ask-check.py` asks through the `/bi` proxy and at the root (devlog_447)
- [ ] `dashboards sync`: say why a dashboard is not covered (a chart on a dataset Ask did not publish) instead of "no longer in Superset"
- [ ] `dashboards sync` / `trace --superset-chart`: record the columns of a chart on a physical dataset (a saved metric), so it can be traced
- [ ] `dashboards adopt`: keep the charts traceable (the bundle's measure alias against the mart's measure name)
- [ ] `dashboards change` on DuckDB gold: reconcile a change to what a chart counts without Trino (with P7.7's open point)
- [ ] `dashboards change --text`: the 7B local model fails on plain wording; a retry returns the cached failure
- [ ] Console: the Extraction page's plan panel overflows at 1280 px
- [ ] Dolibarr estate: the review sign-off and the plan's approval by a person (C4) are still open; the video shows them waiting

## No silent loss (RFC 0329; devlog_448)

- [x] A, B: references (`source_sha256`, `content_sha256`), `ekos_source`, `source_cut` (v1.10.0)
- [x] D: `ekos coverage --loss`, `--fail-on-loss` (v1.10.0)
- [x] Redaction: typed secrets, declarations keep their type, placeholders that parse (v1.10.0)
- [ ] C: `ekos ask` reads sources through `source_ref` (measure on the eval set first: longer prompts); references for database routines, Confluence, GitHub and documents
- [ ] D rest: one record shape for a cut text; 600-character bodies are cut without a mark
- [ ] E: search over text outside symbols (an index is a copy of a kind: needs a decision)
- [ ] F: behaviour as facts — error messages with their condition, default values, argument parsing
- [ ] `ekos ask` / MCP search over cited fragments: branch measured on typst, retrieval 38 → 130 of 132, answers not better (23.4 against 27.0 of 30, five runs each); not merged, needs a larger run
- [ ] Calls between files and crates are not linked for Rust (RFC 0041)
