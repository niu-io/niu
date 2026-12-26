-- Each decision is retained. Only the latest version can fund new reservations.
CREATE TABLE provider_rate_recovery (
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    version BIGINT NOT NULL CHECK (version > 0),
    vendor_revision BIGINT NOT NULL,
    currency TEXT NOT NULL CHECK (currency IN ('USD','CNY')),
    cap_nanos BIGINT NOT NULL CHECK (cap_nanos BETWEEN 0 AND 50000000),
    allocated_nanos BIGINT NOT NULL DEFAULT 0 CHECK (allocated_nanos BETWEEN 0 AND cap_nanos),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL,
    actor_kind TEXT NOT NULL,
    actor_operator_id UUID,
    PRIMARY KEY (vendor_id, version)
);
