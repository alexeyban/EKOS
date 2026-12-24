# Devlog 435 — EKOS Studio P7.11: a dashboard change started from the dashboard

**Date:** 2026-12-24
**PRs:** none (pushed to main); the code is ekos-lakehouse 748f2a6
**Branch:** main

---

## Summary

A person can now start a dashboard change from the dashboard. The health header in Superset links to a lakehouse
console page that runs RFC 0258's flow for that dashboard: adopt it if EKOS did not publish it, ask for the change
in words, review it, request the merge. On the Dolibarr estate, a change asked for by a second person became a copy
on a branch with an open merge request, which is RFC 0319's exit for P7.11. EKOS's code did not change: the page
uses P7.9's selections from the URL.

---

## P7.11

### Problem / motivation
RFC 0319 §4.4 point 9: stage 1 reaches RFC 0258's change flow from a link on the dashboard; stage 2 makes it a
header action.

### What was built
See ekos-lakehouse devlog_84 and RFC 0319 §9.6: `--superset-dashboard` on change/versions/branches,
`lakehouse dashboards list`, the "Change a dashboard" page, the header link, and `unchanged` for a change that
changes nothing (found live).

### Decisions
- The page offers merge as an action of class review. The console fills `--as` with the signed-in person, and
  `merge` itself checks that the person is the dashboard's author or a reviewer.
- A change in words needs the `requirements` task on a local model for the demo. It is never run metered without
  `--allow-metered`.

---

## Knowledge Captured

- In this project's tests, 3B local models could not follow the dashboard delta schema, while 7B could. Even the
  7B draft added a term nobody asked for, so a change must always go through its preview and review.
- Undo a live test of a git-backed flow by closing its branches (that removes the copies in Superset), resetting
  the pipeline repository to the HEAD saved before, and moving the test's request file aside.

---

## Files Changed

| File | Change summary |
| --- | --- |
| `ekos/docs/rfcs/0319-studio-superset-integration.md` | §9.6 |
| `TODO.md`, `docs/REFERENCE.md`, self-documentation, `CLAUDE.md` | P7.11 |
