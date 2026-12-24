-- EKOS Studio's one PostgreSQL (RFC 0320 §4.7): a schema per store that can use it. Run once, when the data
-- directory is created (/docker-entrypoint-initdb.d, or the Helm chart's init container). The console's own database
-- stays SQLite in the EKOS home.
CREATE SCHEMA IF NOT EXISTS superset;   -- Superset's metadata (its search_path)
CREATE SCHEMA IF NOT EXISTS flow;       -- ekos-flow's state (EKOS_FLOW_STATE)
