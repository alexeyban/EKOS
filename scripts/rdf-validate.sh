#!/usr/bin/env bash
# RFC 0270 — independent validation of `ekos export rdf` with Apache Jena, a parser and a store
# from another project than the one EKOS writes with (oxttl):
#
#   1. compile tests/fixtures/ossie-tpcds (business semantics on, so the ledger holds hypotheses)
#   2. export N-Quads, TriG, Turtle and JSON-LD (claims and provenance included) and the vocabulary;
#      `riot --validate` must accept every file without an error or a warning
#   3. load the N-Quads into a Jena TDB2 store and ask it, in SPARQL, how many quads each named
#      graph holds: the answer must be what the export's default graph states
#   4. run the documented queries of docs/sparql/ in Jena and in `ekos sparql` (Oxigraph's
#      engine over the same export): the two engines must give the same rows
#   5. with --ledgersmb: the same for LedgerSMB (cloned at LEDGERSMB_REF unless a directory is given)
#
# Usage: scripts/rdf-validate.sh [--out DIR] [--ledgersmb [DIR]]
#   EKOS_BIN=<path>      the ekos binary (default: build ekos/target/debug/ekos)
#   JENA_HOME=<dir>      an Apache Jena distribution (default: download JENA_VERSION, SHA-512 checked)
# Needs java 11+, curl and git. Writes every export, every log and summary.md to the output
# directory; exits non-zero on any failure.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
JENA_VERSION="${JENA_VERSION:-4.10.0}"
JENA_SHA512="${JENA_SHA512:-c1097988fda802d157d031ba79007fd949a8ca2556bb383134021f48b44ade511ba6e2690ac4b1548c57df0476267f18ffce94101a87e094c0a161a78766d341}"
LEDGERSMB_REF="${LEDGERSMB_REF:-1.13.9}"
OUT=""
LEDGERSMB=""
while [[ $# -gt 0 ]]; do
  arg="$1"
  next="${2:-}"
  case "$arg" in
    --out) OUT="$next"; shift 2 ;;
    --ledgersmb)
      LEDGERSMB="clone"
      shift
      if [[ -n "$next" && "$next" != --* ]]; then
        LEDGERSMB="$next"
        shift
      fi
      ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
OUT="${OUT:-$WORK/report}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
SUMMARY="$OUT/summary.md"

step() {
  local msg="$*"
  printf '\n== %s\n' "$msg"
}
record() {
  local name="$1" result="$2"
  printf '| %s | %s |\n' "$name" "$result" >> "$SUMMARY"
}
die() {
  local name="$1" why="$2"
  record "$name" "**FAIL** — $why"
  echo "FAIL: $name — $why" >&2
  exit 1
}

# ── tools ──────────────────────────────────────────────────────────────────────────────────
if [[ -z "${EKOS_BIN:-}" ]]; then
  step "building ekos"
  (cd "$ROOT/ekos" && cargo build -q -p ekos)
  EKOS_BIN="$ROOT/ekos/target/debug/ekos"
fi
if [[ -z "${JENA_HOME:-}" ]]; then
  step "downloading Apache Jena $JENA_VERSION"
  archive="$WORK/jena.tar.gz"
  curl --proto '=https' --tlsv1.2 -sSfL -o "$archive" \
    "https://archive.apache.org/dist/jena/binaries/apache-jena-$JENA_VERSION.tar.gz"
  echo "$JENA_SHA512  $archive" | sha512sum --check --quiet
  tar -xzf "$archive" -C "$WORK"
  JENA_HOME="$WORK/apache-jena-$JENA_VERSION"
fi
RIOT="$JENA_HOME/bin/riot"
export EKOS_HOME="$WORK/home" NO_COLOR=1
unset EKOS_PROJECT EKOS_TENANT EKOS_CONFIG EKOS_WORKSPACE EKOS_READ_SCOPE

{
  echo "# EKOS RDF export — validation with Apache Jena"
  echo
  echo "- EKOS: \`$("$EKOS_BIN" --version)\` ($(git -C "$ROOT" rev-parse --short HEAD))"
  echo "- Apache Jena: \`$("$RIOT" --version 2>&1 | head -n 1)\`"
  echo
  echo "| Check | Result |"
  echo "|---|---|"
} > "$SUMMARY"

pipeline() {
  local ws="$1" stage
  for stage in build recover resolve compile commit; do
    (cd "$ws" && "$EKOS_BIN" "$stage" > "$OUT/pipeline-$(basename "$ws")-$stage.log" 2>&1) \
      || die "compile $(basename "$ws")" "ekos $stage failed, see pipeline-$(basename "$ws")-$stage.log"
  done
}

# `riot --validate` must report no error and no warning, with one exception: U+FFFD in a string.
# That character is in the ledger because a source file was not valid UTF-8 when it was read; the
# export writes text as stored, the literal is legal RDF, and riot only warns (and then exits
# non-zero). Such warnings are counted in the summary; anything else riot says is a failure.
validate() {
  local name="$1" file="$2" log status=0 replaced note=""
  log="$OUT/$(basename "$file").riot.log"
  "$RIOT" --validate "$file" > "$log" 2>&1 || status=$?
  if grep -E 'WARN|ERROR' "$log" | grep -qv 'Unicode replacement character U+FFFD in string'; then
    die "$name" "riot reported a problem in $(basename "$file"), see $(basename "$log")"
  fi
  replaced="$(grep -c 'Unicode replacement character U+FFFD in string' "$log" || true)"
  if [[ "$status" -ne 0 && "$replaced" -eq 0 ]]; then
    die "$name" "riot rejected $(basename "$file"), see $(basename "$log")"
  fi
  if [[ "$replaced" -gt 0 ]]; then
    note="; $replaced literal(s) hold U+FFFD from source text that was not UTF-8"
  fi
  record "$name" "valid — $(wc -c < "$file" | tr -d ' ') bytes$note"
}

# The quads per named graph a TDB2 store holds after loading the N-Quads, against the counts
# the export's default graph states.
load_and_count() {
  local name="$1" file="$2" store counted stated
  store="$WORK/tdb-$name"
  "$JENA_HOME/bin/tdb2.tdbloader" --loc "$store" "$file" > "$OUT/$name.tdbloader.log" 2>&1 \
    || die "$name: load into TDB2" "tdb2.tdbloader failed, see $name.tdbloader.log"
  counted="$("$JENA_HOME/bin/tdb2.tdbquery" --loc "$store" --results=TSV \
    'SELECT ?g (COUNT(*) AS ?n) WHERE { GRAPH ?g { ?s ?p ?o } } GROUP BY ?g ORDER BY ?g' \
    | tail -n +2)"
  stated="$("$JENA_HOME/bin/tdb2.tdbquery" --loc "$store" --results=TSV \
    'SELECT ?g ?n WHERE { ?g <https://ekos.dev/ns#quadCount> ?n . FILTER(?n > 0) } ORDER BY ?g' \
    | tail -n +2)"
  printf '%s\n' "$counted" > "$OUT/$name.counted.tsv"
  printf '%s\n' "$stated" > "$OUT/$name.stated.tsv"
  if [[ -z "$counted" || "$counted" != "$stated" ]]; then
    die "$name: counts in TDB2" "the store's counts differ from the stated ones (see $name.counted.tsv, $name.stated.tsv)"
  fi
  record "$name: loaded into Jena TDB2, counted in SPARQL" \
    "$(printf '%s\n' "$counted" | cut -f 2 | paste -sd+ - | bc) quads in $(printf '%s\n' "$counted" | wc -l | tr -d ' ') named graphs, as stated"
}

# The first example query of docs/rdf.md: the tables that refer to one table, each with the
# source line that says so. It joins a plain edge, its relationship node and an evidence record
# across two graphs, so an answer means all three are there and agree.
referrers() {
  local name="$1" target="$2" rows
  rows="$("$JENA_HOME/bin/tdb2.tdbquery" --loc "$WORK/tdb-$name" --results=TSV "
    PREFIX ekos:  <https://ekos.dev/ns#>
    PREFIX ekosr: <https://ekos.dev/ns/rel#>
    PREFIX prov:  <http://www.w3.org/ns/prov#>
    PREFIX rdfs:  <http://www.w3.org/2000/01/rdf-schema#>
    SELECT DISTINCT ?table ?path WHERE {
      GRAPH <urn:ekos:graph/facts> {
        ?target a ekos:Table ; rdfs:label \"$target\" .
        ?t ekosr:ForeignKey ?target ; rdfs:label ?table .
        ?r ekos:from ?t ; ekos:to ?target ; prov:wasDerivedFrom ?e .
      }
      GRAPH <urn:ekos:graph/provenance> { ?e ekos:sourcePath ?path }
    } ORDER BY ?table" | tail -n +2)"
  printf '%s\n' "$rows" > "$OUT/$name.referrers.tsv"
  if [[ -z "$rows" ]]; then
    die "$name: SPARQL over edges and evidence" "no table refers to $target with evidence"
  fi
  record "$name: tables referring to \`$target\`, with evidence (SPARQL)" \
    "$(printf '%s\n' "$rows" | wc -l | tr -d ' ') row(s)"
}

# RFC 0270 R2: every query of docs/sparql/ answered by Jena over the loaded N-Quads and by
# `ekos sparql` over the same ledger. Two engines from two projects, one query file, the same
# rows (compared as SPARQL CSV, sorted: only some of the queries fix an order for every row).
documented_queries() {
  local name="$1" ws="$2" query base jena ekos same=0
  for query in "$ROOT"/docs/sparql/*.rq; do
    base="$(basename "$query" .rq)"
    jena="$OUT/$name.$base.jena.csv"
    ekos="$OUT/$name.$base.ekos.csv"
    "$JENA_HOME/bin/tdb2.tdbquery" --loc "$WORK/tdb-$name" --results=CSV --query "$query" \
      2> "$OUT/$name.$base.jena.log" | tr -d '\r' | sort > "$jena" \
      || die "$name: $base in Jena" "tdb2.tdbquery failed, see $name.$base.jena.log"
    (cd "$ws" && "$EKOS_BIN" sparql --file "$query" --format csv --include claims,provenance \
      2> "$OUT/$name.$base.ekos.log") | tr -d '\r' | sort > "$ekos" \
      || die "$name: $base in ekos sparql" "ekos sparql failed, see $name.$base.ekos.log"
    if [[ "$(wc -l < "$ekos")" -lt 2 ]]; then
      die "$name: $base" "ekos sparql returned no row"
    fi
    cmp -s "$jena" "$ekos" \
      || die "$name: $base" "Jena and ekos sparql disagree (see $name.$base.jena.csv, $name.$base.ekos.csv)"
    same=$((same + 1))
  done
  if [[ "$same" -ne 11 ]]; then
    die "$name: documented queries" "expected 11 query files in docs/sparql, found $same"
  fi
  record "$name: the $same documented queries, Jena against \`ekos sparql\`" "the same rows"
}

export_and_validate() {
  local name="$1" ws="$2" format file
  for format in nq trig ttl jsonld; do
    file="$OUT/$name.$format"
    (cd "$ws" && "$EKOS_BIN" export rdf --include claims,provenance --out "$file" \
      > "$OUT/$name.$format.export.log" 2>&1) \
      || die "$name: export .$format" "ekos export rdf failed, see $name.$format.export.log"
    validate "$name: .$format" "$file"
  done
  (cd "$ws" && "$EKOS_BIN" export rdf --include claims,provenance --out "$WORK/again.nq" > /dev/null 2>&1)
  cmp -s "$OUT/$name.nq" "$WORK/again.nq" || die "$name: determinism" "two exports of one ledger differ"
  record "$name: second export" "byte-identical"
  if grep -qi 'owl#sameAs' "$OUT/$name.nq"; then
    die "$name: no owl:sameAs" "an export states owl:sameAs"
  fi
  load_and_count "$name" "$OUT/$name.nq"
  # R3: the JSON-LD file is the same dataset — the same counts after Jena reads it.
  load_and_count "$name-jsonld" "$OUT/$name.jsonld"
}

# ── 1–3. the TPC-DS fixture ────────────────────────────────────────────────────────────────
step "compiling tests/fixtures/ossie-tpcds"
WS="$WORK/tpcds"
mkdir -p "$WS"
cp -r "$ROOT/tests/fixtures/ossie-tpcds/db" "$WS/db"
(cd "$WS" && "$EKOS_BIN" init > "$OUT/init-tpcds.log" 2>&1)
printf '\n[semantics]\nenabled = true\n\n[recover.sql]\ndefault-dialect = "postgres"\n' >> "$WS/ekos.toml"
pipeline "$WS"
step "exporting and validating"
export_and_validate tpcds "$WS"
referrers tpcds date_dim
step "the documented queries in two engines"
documented_queries tpcds "$WS"
"$EKOS_BIN" export rdf --vocabulary > "$OUT/ekos.ttl"
validate "vocabulary (ekos.ttl)" "$OUT/ekos.ttl"
cmp -s "$OUT/ekos.ttl" "$ROOT/ekos/crates/rdf-gen/ekos.ttl" \
  || die "vocabulary (ekos.ttl)" "the checked-in file is not what the binary prints"

# ── 4. LedgerSMB ───────────────────────────────────────────────────────────────────────────
if [[ -n "$LEDGERSMB" ]]; then
  if [[ "$LEDGERSMB" == "clone" ]]; then
    step "cloning LedgerSMB at $LEDGERSMB_REF"
    git clone -q --depth 1 --branch "$LEDGERSMB_REF" https://github.com/ledgersmb/LedgerSMB.git "$WORK/ledgersmb"
  else
    step "copying LedgerSMB from $LEDGERSMB"
    mkdir -p "$WORK/ledgersmb"
    git -C "$LEDGERSMB" archive HEAD | tar -x -C "$WORK/ledgersmb"
  fi
  WS="$WORK/ledgersmb"
  (cd "$WS" && "$EKOS_BIN" init --detect > "$OUT/init-ledgersmb.log" 2>&1) \
    || die "compile ledgersmb" "ekos init --detect failed, see init-ledgersmb.log"
  step "compiling LedgerSMB"
  pipeline "$WS"
  step "exporting and validating LedgerSMB"
  export_and_validate ledgersmb "$WS"
fi

record "all" "passed"
echo
cat "$SUMMARY"
