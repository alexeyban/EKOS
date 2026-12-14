# Devlog 401 — RFC 0298 guide: tables named in words, articles that fit

**Date:** 2026-12-14
**PRs:** direct to main
**Branch:** main

---

## Summary
The hosted narration run (devlog_400) showed that the guide's facts named a referenced table by
its table name ("must refer to c bpartner"), kept the dictionary's title case inside sentences
("asset Disposed") and always wrote "a" ("a asset"). A model repeats what the facts say, so the
fix is in the facts and in the template text alike. The guide now names any table by the business
name its key column has in the application dictionary, writes it in sentence case, and picks
"a" or "an".

---

## What changed

### Problem / motivation
Before: "Each order must refer to: c bpartner, c doctype." and "A asset transfer may refer to a
asset (`a_asset_id`)." The same words went into the narration bundle, so Sonnet 5.5 repeated them.

### What was built
| Piece | What it does |
|---|---|
| `dictionary_name(m, t)` | the key column's `business_name` from the model table (`C_BPartner_ID` → "Business Partner") when it says more than the column name |
| `table_words` / `table_noun` | any table's name, for a heading or a list / inside a sentence; every guide reference to another table goes through them (entity links, relationships, marts, flows, conflicts, personal data, the narration facts) |
| `without_module` | the fallback without a known product module prefix when two words or more remain (`A_Asset_Transfer` → "Asset transfer"); a kept prefix stays upper case ("GL journal") |
| `in_sentence` | lowers a capitalised word, keeps an acronym or mixed-case word ("RMA line", "BPartner") |
| `a` / `article` | "a" or "an", looking through a Markdown link; an acronym is read letter by letter ("an RMA") |

`business_name` (the entity's own title) uses the same fallback. The must-refer fact is now an
"and" list with articles ("Each order must refer to a business partner, a document type, and a
warehouse").

### Measured
iDempiere pack regenerated (no model calls): "refer to a [business partner]", "an [invoice]",
"an RMA", "# Asset transfer (a_asset_transfer)"; nothing left of "c bpartner", "a asset" or
"Asset Disposed" inside sentences.

---

## Knowledge Captured
- A narration bundle's facts are part of its cache key: this change invalidates every cached
  narration answer, so the next `--narrate` run asks the model again for each block.
- `char::is_ascii_uppercase` takes `&self` and does not fit `chars().all(...)`; `char::is_uppercase`
  takes `self` and does (Sonar S1612 wants the method reference).

---

## Files Changed
| File | Change summary |
|---|---|
| `ekos/crates/docs-gen/src/estate/guide.rs` | table names in words, sentence case, articles; test `names_read_as_words_inside_a_sentence` |
| `TODO.md`, `CLAUDE.md` | follow-up ticked; latest devlog number |
