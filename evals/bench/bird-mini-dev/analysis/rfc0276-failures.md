# RFC 0276 Part 0 — what knowledge K2's tune failures lacked

Run: `20261105T150640-k2-tune` (Haiku 5.5, 198 tune questions, 150 correct, 48 failed).
Each failure was read beside BIRD's gold SQL; gold is used here only to name the cause. No gold
text is copied. One tag per failure, the main cause.

| Tag | Knowledge that was missing | Question ids | Count |
|---|---|---|---|
| `placeholder` | a value that means "missing": `'-'`, or a text of spaces | 211, 226, 347, 375, 378 | 5 |
| `format` | numbers, years or times stored as text: compare by converting | 69, 102, 265, 277, 393, 404 | 6 |
| `grain` | one table holds rows of two levels; a code column tells which (`rtype` 'S' / 'D') | 15, 34, 43 | 3 |
| `twin` | the same attribute in two joined tables, or a denormalised copy that is mostly empty | 1, 24, 123 | 3 |
| `entity` | a table's rows are printings; the thing asked about is identified by `name` | 71, 82, 88, 110 | 4 |
| `repeated` | one kind of value spread over numbered columns | 190 | 1 |
| `pattern` | a query shape: round half away from zero, an anti-join on another year, a cohort mean counting members with no rows | 245, 251, 365 | 3 |
| `reading` | how the question is read: which column, which cohort, which output shape | 7, 30, 40, 41, 51, 52, 93, 106, 107, 137, 146, 153, 159, 175, 179, 181, 218, 229, 387, 430, 479, 491, 499 | 23 |

**The gate (≥ 3 failures per layer):**
- Part A (data conventions: `placeholder`, `format`, `grain`, `twin`, `repeated`): 18 failures. It passes.
- Part B (`pattern`): 3. It passes, just.
- `entity` (4) is not in the plan. A table whose name column repeats on most rows is a data fact, so
  it joins Part A as "rows per value".

Ceiling: if every targeted failure were fixed, 150 + 25 = 175 of 198 (88.4%). Expected: a fraction
of that.
