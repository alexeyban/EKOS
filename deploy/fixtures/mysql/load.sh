#!/usr/bin/env bash
# RFC 0323 — loads Sakila into the MySQL and MariaDB servers of docker-compose.mysql.yml and creates
# the read-only user `ekos_ro` (password `ekos-ro-local-only`). Sakila is downloaded from
# dev.mysql.com (BSD licence) into ~/.cache/ekos-testbed/mysql and checked against a pinned SHA-256.
set -euo pipefail
cache="${EKOS_TESTBED_CACHE:-$HOME/.cache/ekos-testbed}/mysql"
sha=7e4ca26ed9ee0986e01a529a6010ac302db82d4dab12adf8d9e8a267ca1f67cd
mkdir -p "$cache"
if [[ ! -f "$cache/sakila-db.tar.gz" ]]; then
  curl -sSL -o "$cache/sakila-db.tar.gz" https://downloads.mysql.com/docs/sakila-db.tar.gz
fi
echo "$sha  $cache/sakila-db.tar.gz" | sha256sum -c --quiet
tar -C "$cache" -xzf "$cache/sakila-db.tar.gz"

grants="CREATE USER IF NOT EXISTS 'ekos_ro'@'%' IDENTIFIED BY 'ekos-ro-local-only';
GRANT SELECT, SHOW VIEW, SHOW DATABASES, EXECUTE, PROCESS ON *.* TO 'ekos_ro'@'%';"

for service in mysql mariadb; do
  client=mysql
  if [[ "$service" == "mariadb" ]]; then
    client=mariadb
  fi
  run() {
    docker compose -f "$(dirname "$0")/../../../docker-compose.mysql.yml" exec -T "$service" \
      "$client" -uroot -pekos-root-local-only "$@"
  }
  run < "$cache/sakila-db/sakila-schema.sql"
  run < "$cache/sakila-db/sakila-data.sql"
  echo "$grants" | run
  echo "$service: sakila loaded, ekos_ro ready"
done
