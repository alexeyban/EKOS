#!/usr/bin/env bash
# RFC 0274 §2.2 — score a run with BIRD-CRITIC's own evaluator (bird-bench/BIRD-CRITIC-1, pinned).
#
#   score.sh <run-dir> <gold.jsonl> [--gold-mode] [--threads N]
#
# <gold.jsonl> is BIRD's flash_sol.jsonl, mailed on request (instance_id, sol_sql, test_cases). The
# script merges the gold into the run's predictions (<run-dir>/eval/scored.jsonl), runs
# wrapper_evaluation_postgresql.py --mode pred in the evaluator container against the evaluation
# server, and leaves BIRD's report and *_output_with_status.jsonl in <run-dir>/eval/. Then:
#   ekos eval critic report <run-dir>
# --gold-mode runs the gold SQL instead of the predictions: a check that the server is BIRD's.
set -euo pipefail

BIRD_REPO="https://github.com/bird-bench/BIRD-CRITIC-1"
BIRD_COMMIT="2dd89b629c3849fb1eb549dabebca127445a208a"

usage="usage: score.sh <run-dir> <gold.jsonl> [--gold-mode] [--threads N]"
args=("$@")
[[ ${#args[@]} -ge 2 ]] || { echo "$usage" >&2; exit 2; }
run_dir="${args[0]}"
gold="${args[1]}"
mode="pred"
threads="4"
i=2
while [[ $i -lt ${#args[@]} ]]; do
  arg="${args[$i]}"
  case "$arg" in
    --gold-mode) mode="gold"; i=$((i + 1)) ;;
    --threads) threads="${args[$((i + 1))]:-}"; i=$((i + 2)) ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
run_dir="$(cd "$run_dir" && pwd)"
[[ -f "$run_dir/predictions.jsonl" ]] || { echo "$run_dir has no predictions.jsonl" >&2; exit 1; }
[[ -f "$gold" ]] || { echo "no gold file at $gold" >&2; exit 1; }

checkout="$here/data/BIRD-CRITIC-1"
if [[ ! -d "$checkout/.git" ]]; then
  git clone --quiet "$BIRD_REPO" "$checkout"
fi
git -C "$checkout" fetch --quiet origin "$BIRD_COMMIT" 2>/dev/null || true
git -C "$checkout" checkout --quiet "$BIRD_COMMIT"

eval_dir="$run_dir/eval"
mkdir -p "$eval_dir"
python3 -I - "$run_dir/predictions.jsonl" "$gold" "$eval_dir/scored.jsonl" "$mode" <<'PY'
import json, sys
preds_path, gold_path, out_path, mode = sys.argv[1:5]
gold = {}
with open(gold_path, encoding="utf-8") as f:
    for line in f:
        if line.strip():
            g = json.loads(line)
            gold[str(g["instance_id"])] = g
missing = 0
with open(preds_path, encoding="utf-8") as f, open(out_path, "w", encoding="utf-8") as out:
    for line in f:
        if not line.strip():
            continue
        p = json.loads(line)
        g = gold.get(str(p["instance_id"]))
        if g is None:
            missing += 1
            continue
        # The task's public fields come from the run; BIRD's gold file may hold only
        # instance_id, sol_sql and test_cases.
        rec = dict(p)
        rec["sol_sql"] = g["sol_sql"]
        rec["test_cases"] = g["test_cases"]
        if mode == "gold":
            rec.pop("pred_sqls", None)
        out.write(json.dumps(rec, ensure_ascii=False) + "\n")
if missing:
    sys.exit(f"{missing} predictions have no gold record: is this the right gold file?")
PY

export EKOS_CRITIC_EVAL_DIR="$eval_dir"
compose=(docker compose -f "$here/docker-compose.yml" --profile score)
# Build only the evaluator; the server must already be up (it is never rebuilt or restarted here).
"${compose[@]}" build evaluator
"${compose[@]}" run --rm --no-deps evaluator \
  python /app/src/wrapper_evaluation_postgresql.py --jsonl_file /app/data/scored.jsonl \
  --mode "$mode" --logging save --num_threads "$threads"
echo "BIRD's report: $eval_dir/scored_report.txt"
echo "Next: ekos eval critic report $run_dir"
