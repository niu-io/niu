-- Immutable operator decisions. Saving a draft never replaces the published notices.
CREATE TABLE service_policy_revisions (
    revision BIGINT PRIMARY KEY CHECK (revision > 0),
    action TEXT NOT NULL CHECK (action IN ('draft', 'publish', 'withdraw')),
    edition TEXT NOT NULL,
    settings JSONB NOT NULL CHECK (jsonb_typeof(settings) = 'object'),
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('operator', 'installation')),
    actor_id UUID,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK ((actor_kind = 'operator') = (actor_id IS NOT NULL))
);

CREATE INDEX service_policy_publication
    ON service_policy_revisions (revision DESC) WHERE action <> 'draft';
