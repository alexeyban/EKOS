#!/usr/bin/env bash
# RustSec advisory check over every Cargo workspace in the repo, plus a lockfile-freshness check.
#
# The same thing `.github/workflows/audit.yml` runs, for local use. Most commits here carry
# `[skip ci]`, which is how RUSTSEC-2026-0285 (rustls) sat unnoticed until devlog_222, so run this
# before merging locally.
#
#   scripts/audit.sh            # fails on any vulnerability or stale lockfile (one stated
#                               # exception: see OXIGRAPH_ADVISORIES below)
#
# Unmaintained-crate warnings are printed but do not fail the run: the roadmap at the repo root tracks them, and
# replacing a crate is a planned change, not something to force under a red gate.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
workspaces=(ekos tests/integration benchmark)

if ! command -v cargo-audit >/dev/null 2>&1; then
  echo "cargo-audit not installed: cargo install cargo-audit --locked --version 0.22.2" >&2
  exit 2
fi

# ── The one exception (owner's decision, 2026-11-30, RFC 0270 §11.6) ────────────────────────
# Oxigraph 0.5 (`ekos sparql`) pins quick-xml 0.37, which has two advisories, both in XML
# *reading*: RUSTSEC-2026-0194 (quadratic time on a start tag's attributes) and RUSTSEC-2026-0195
# (unbounded namespace allocation in `NsReader`). EKOS reads no XML through it: the SPARQL engine
# is built without an HTTP client, so no `SERVICE` answer is parsed, no RDF/XML is loaded, and the
# only quick-xml code called is the writer behind `ekos sparql --format xml`. Upstream's main
# branch is on quick-xml 0.42; no release has it yet (oxigraph/oxigraph#2006).
#
# The exception is as narrow as it can be made, and it ends by itself:
#   - it applies only when every quick-xml older than 0.41 in the lockfile is 0.37.x and is used
#     by `sparesults` and `oxrdfxml` alone — another dependent makes the advisories fatal again;
#   - it applies only while the locked Oxigraph is 0.5.x — after an upgrade the two ids are no
#     longer ignored, so a release that still carried the old quick-xml would fail here.
# Remove this block when Oxigraph is upgraded.
OXIGRAPH_ADVISORIES=(RUSTSEC-2026-0194 RUSTSEC-2026-0195)
oxigraph_exception() {
  local dir="$1" version minor old=0 dependents
  grep -A1 '^name = "oxigraph"$' "$dir/Cargo.lock" | grep -q '^version = "0\.5\.' || return 1
  while read -r version; do
    minor="${version#0.}"
    minor="${minor%%.*}"
    if [[ "$version" == 0.* && "$minor" -lt 41 ]]; then
      if [[ "$minor" -ne 37 ]]; then
        return 1
      fi
      old=1
    fi
  done < <(grep -A1 '^name = "quick-xml"$' "$dir/Cargo.lock" | sed -n 's/^version = "\(.*\)"$/\1/p')
  if [[ "$old" -eq 0 ]]; then
    return 1
  fi
  # The name of every package whose dependency list holds quick-xml 0.37.
  dependents="$(awk '
    /^name = "/ { name = substr($0, 9, length($0) - 9) }
    /^ "quick-xml 0\.37\./ { print name }
  ' "$dir/Cargo.lock" | sort -u | tr '\n' ' ')"
  [[ "$dependents" == "oxrdfxml sparesults " ]]
}

status=0
for ws in "${workspaces[@]}"; do
  echo "── ${ws}"
  # A lockfile that no longer matches its manifests is what `--locked` refuses. benchmark/ and
  # tests/integration/ drifted this way while CI was skipped (devlog_222).
  if ! (cd "$root/$ws" && cargo metadata --locked --format-version 1 >/dev/null); then
    echo "   stale Cargo.lock — run \`cargo update --workspace\` in ${ws}" >&2
    status=1
  fi
  # Exits non-zero on a vulnerability; unmaintained/unsound warnings are reported, not fatal.
  ignore=()
  if oxigraph_exception "$root/$ws"; then
    for advisory in "${OXIGRAPH_ADVISORIES[@]}"; do
      ignore+=(--ignore "$advisory")
    done
    echo "   exception: ${OXIGRAPH_ADVISORIES[*]} (quick-xml 0.37 under Oxigraph 0.5; see the top of this script)"
  fi
  if ! (cd "$root/$ws" && cargo audit --quiet "${ignore[@]}"); then
    status=1
  fi
done
exit "$status"
