# RFC 0274 — the BIRD-CRITIC PostgreSQL evaluation server, as BIRD's own
# evaluation/env/Dockerfile.postgresql (bird-bench/BIRD-CRITIC-1 @ 2dd89b62, MIT).
FROM postgres:14.12
RUN apt-get update \
    && apt-get install -y --no-install-recommends postgis postgresql-14-postgis-3 \
    && rm -rf /var/lib/apt/lists/*
COPY init-databases_postgresql.sh /docker-entrypoint-initdb.d/
RUN chmod +x /docker-entrypoint-initdb.d/init-databases_postgresql.sh
# The image's entrypoint drops to this user anyway; start as it.
USER postgres
