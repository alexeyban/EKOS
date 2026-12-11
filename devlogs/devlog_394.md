# Devlog 394 — Governance, data quality and decision records (RFC 0296)

**Date:** 2026-12-11
**PRs:** none (pushed to main after local gates)
**Branch:** main → main

---

## Summary

RFC 0296 is built, split between ekos-lakehouse's lakehouse-docs (devlog_51) and EKOS:
- **lakehouse-docs:** data-quality rules (`DQ-nnn`), one ADR file per decision, classification, RACI ownership,
  metadata management, and the data product's half of the risk and technical-debt registers.
- **EKOS estate:** the source's half of the registers and its RFC 0213 review subjects as decision records.
- **EKOS composer:** merges the two halves of each register into one page, the way it already merged the
  glossaries.

Checked on iDempiere composed with the lakehouse-docs Pagila fixture:
- Must coverage went from 11 to 13 of 20 (DQ-RULES and ADR are must).
- GOV-CLASS, GOV-OWN, GOV-META, RISK and DEBT are generated.
- All 22 iDempiere integrity findings of warning or above are in the risk register.
- 1,291 files, 39,933 links, 0 broken; a second run writes nothing.

---

## RFC 0296 — EKOS side

### Problem / motivation

The risk register has to show the source application's findings (integrity, conflicts, questions) and the data
product's (failing rules, unhealthy tables). The two come from different generators. Review sign-offs, which the
RFC wants as ADRs, live in the EKOS ledger, which lakehouse-docs never reads.

### What was built

| Component | Change |
|---|---|
| `docs-gen/src/estate/registers.rs` (new) | `findings/risks.md`, `findings/tech-debt.md`, `review-decisions/index.md` + one page per review subject |
| `docs-gen/src/estate.rs` | `SubjectLine.signed_at` / `note`; the registers in `build` and on the home; `ESTATE_VERSION` 5 |
| `docs-gen/src/compose.rs` | `MERGED` + `merged_page` (glossary, risks, tech-debt; headings demoted under each generator's section); a covered page makes an artifact *partial* when its generator is absent |
| `docs-gen/src/profile.rs` | composer names `risks`, `tech-debt` |
| `docs-gen/profiles/data-project.yaml` | merges for both registers, `review-decisions/**` → `architecture/decisions/`; DQ-RULES, ADR, GOV-CLASS/OWN/META from lakehouse-docs; RISK and DEBT composer pages |
| `cli/src/commands/docs_estate.rs` | fills `signed_at` and the stale / revoke note from `SignState` |

### Implementation details worth remembering

- **Source risks:**
  - integrity error → High, warning → Medium, one risk each;
  - conflicts grouped by type, with the number of tables;
  - invalid live objects as one High risk;
  - Talend findings grouped by class;
  - open questions, highest priority first (blocking ones are High).
- **Impact of a source-table risk:** foreign keys into the table, and routines that read or write it.
- **Review subject → status:** `valid` → Accepted, `stale` → Superseded (with the counts of what changed),
  `revoked` → Deprecated (with the reason), unsigned → Proposed.
- **Composer, merged pages:** the data product's section comes first. The merged page's own `##` headings become
  `###` (outside code fences), so each side's "Mitigations" sits under its own section.

### Decisions

- **The estate writes the source half, not lakehouse-docs.**
  - The estate already holds the integrity summary, conflicts, questions and sign-offs.
  - Feeding them to lakehouse-docs would have needed a new export from the ledger.
- **Registers are merged rather than written twice.**
  - Two pages on one path are refused by the composer.
  - A merge keeps one page per standard artifact, as for the glossary.
- **The review-decisions folder name.**
  - `{path}` in a placement rule is the whole original path.
  - So the estate folder is `review-decisions/`, which lands at `architecture/decisions/review-decisions/`. A
    plain `decisions/` would have collided with the lakehouse ADR index.
- **ADR without lakehouse-docs is *partial*, not *not applicable*.**
  - The source's review decisions are part of the ADR set.
  - "Not applicable" would have dropped those pages.

---

## Knowledge Captured

- **Placement `{path}` is the full original path, not the part after the `from` prefix.**
  - Pick estate folder names so `to: "<dir>/{path}"` does not collide with another generator's pages.
- **The composer's links between pages in one folder are root-relative.** A link from
  `architecture/decisions/index.md` to `risks.md` comes out as `../../architecture/decisions/risks.md`. It resolves;
  test for that form.
- **`MODEL_PAGES` and `ESTATE_PAGES` in `compose.rs` tests end with the same text.** A string replace aimed at one
  hit the other. The result was "two pages are placed at …", because the estate fixture then held the pages twice.
- **lakehouse-docs tests need Python 3.12** (`tomllib` plus the pinned requirements). The system `pytest` is 3.10.
  Run: `uv run --no-project --python 3.12 --with-requirements requirements.txt --with pytest --with responses
  python -m pytest`.

---

## Files Changed

| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/src/estate/registers.rs` | new: source risk / debt registers, review decisions |
| `ekos/crates/docs-gen/src/estate.rs` | `SubjectLine` fields, registers wired in, home links, version 5, test |
| `ekos/crates/docs-gen/src/compose.rs` | merged composer pages, partial ADR without its generator, tests |
| `ekos/crates/docs-gen/src/profile.rs` | composer names |
| `ekos/crates/docs-gen/profiles/data-project.yaml` | RFC 0296 placements and fills |
| `ekos/crates/cli/src/commands/docs_estate.rs` | sign-off date and note |
| `ekos/docs/rfcs/0296-governance-quality-and-decisions-docs.md` | status, implementation notes |
| `TODO.md`, `docs/REFERENCE.md`, `docs/generated/ekos-self-documentation.html`, `CLAUDE.md` | RFC 0296 |
