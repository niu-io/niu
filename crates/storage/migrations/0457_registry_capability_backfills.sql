-- Record one-time routing-registry capability backfills applied atomically
-- inside bootstrap_route_registry under the routing publication writer lock.
CREATE TABLE IF NOT EXISTS registry_capability_backfills (
    name TEXT PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
