#!/usr/bin/env bash
# RFC 0323 — the MySQL corpus the dialect, the stored-program reader and the DDL replay are
# measured on, assembled under ${EKOS_TESTBED_CACHE:-~/.cache/ekos-testbed}/mysql/corpus:
#
#   dolibarr/   Dolibarr 24.0.4's htdocs/install/mysql (tables, data, functions, migration)
#   sakila/     Sakila's schema and data (dev.mysql.com, pinned SHA-256)
#   employees/  the MySQL employees sample (datacharmer/test_db, pinned commit), MySQL files only
#   dumps/      mysqldump / mariadb-dump of Sakila's schema from docker-compose.mysql.yml (when up)
#
# Then: EKOS_MYSQL_CORPUS=<that dir> cargo test -p ekos-recovery --test mysql_corpus
# Nothing is vendored: every input is fetched from its own project at a pinned version.
set -euo pipefail
cache="${EKOS_TESTBED_CACHE:-$HOME/.cache/ekos-testbed}/mysql"
dolibarr_tag=24.0.4
dolibarr_commit=4865620345dcca93e42bad34479d19c850bceea2
employees_commit=56a76a99ec409d70764319a97fa426f7ecaa1ffe
sakila_sha=7e4ca26ed9ee0986e01a529a6010ac302db82d4dab12adf8d9e8a267ca1f67cd
mkdir -p "$cache/corpus"

if [[ ! -d "$cache/dolibarr-$dolibarr_tag" ]]; then
  git clone -q --depth 1 --branch "$dolibarr_tag" https://github.com/Dolibarr/dolibarr.git "$cache/dolibarr-$dolibarr_tag"
fi
test "$(git -C "$cache/dolibarr-$dolibarr_tag" rev-parse HEAD)" = "$dolibarr_commit"

if [[ ! -f "$cache/sakila-db.tar.gz" ]]; then
  curl -sSL -o "$cache/sakila-db.tar.gz" https://downloads.mysql.com/docs/sakila-db.tar.gz
fi
echo "$sakila_sha  $cache/sakila-db.tar.gz" | sha256sum -c --quiet
tar -C "$cache" -xzf "$cache/sakila-db.tar.gz"

if [[ ! -d "$cache/employees" ]]; then
  git clone -q https://github.com/datacharmer/test_db.git "$cache/employees"
fi
git -C "$cache/employees" -c advice.detachedHead=false checkout -q "$employees_commit"

corpus="$cache/corpus"
mkdir -p "$corpus/sakila" "$corpus/employees" "$corpus/dumps"
ln -sfn "$cache/dolibarr-$dolibarr_tag/htdocs/install/mysql" "$corpus/dolibarr"
ln -sf "$cache/sakila-db/sakila-schema.sql" "$cache/sakila-db/sakila-data.sql" "$corpus/sakila/"
for f in "$cache"/employees/*.sql "$cache"/employees/sakila/*.sql; do
  ln -sf "$f" "$corpus/employees/$(basename "$(dirname "$f")")-$(basename "$f")"
done

compose="$(dirname "$0")/../../../docker-compose.mysql.yml"
if docker compose -f "$compose" ps --status running --services 2>/dev/null | grep -q '^mysql$'; then
  docker compose -f "$compose" exec -T mysql mysqldump -uroot -pekos-root-local-only \
    --routines --triggers --events --no-data --databases sakila 2>/dev/null > "$corpus/dumps/sakila-mysql84-nodata.sql"
  docker compose -f "$compose" exec -T mariadb mariadb-dump -uroot -pekos-root-local-only \
    --routines --triggers --events --no-data --databases sakila 2>/dev/null > "$corpus/dumps/sakila-mariadb114-nodata.sql"
fi
echo "corpus ready: $corpus"
