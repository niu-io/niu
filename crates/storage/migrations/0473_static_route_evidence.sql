-- Support bounded, revision-specific lookups without scanning the request ledger.
CREATE INDEX attempts_route_evidence ON attempts
    (resource_id, offer_revision, dispatched_at DESC, id DESC)
    WHERE dispatched_at IS NOT NULL;
