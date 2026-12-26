-- A successful text-only recovery probe cannot verify image output.
-- Keep only one successful generation reference per immutable route identity.
CREATE TABLE verified_image_deliveries (
    route_key TEXT PRIMARY KEY,
    attempt_id UUID NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
