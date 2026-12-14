-- BC1 (.138): Server-backed distinct unsent composer drafts per authorized workspace,
-- owner, and optional conversation so concurrent windows preserve both drafts without
-- conflict banners or destructive overwrites.
CREATE TABLE chat_unsent_drafts (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    project_id UUID NOT NULL,
    owner TEXT NOT NULL,
    session_id UUID NULL,
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    revision BIGINT NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL DEFAULT (clock_timestamp() + interval '30 days'),
    FOREIGN KEY (organization_id, project_id) REFERENCES projects(organization_id, id) ON DELETE CASCADE
);

CREATE INDEX chat_unsent_drafts_owner_recency_idx
    ON chat_unsent_drafts (organization_id, project_id, owner, updated_at DESC, id DESC);

CREATE INDEX chat_unsent_drafts_expires_idx
    ON chat_unsent_drafts (expires_at);

-- Backfill any non-empty unsent draft already stored in the legacy single-slot table.
INSERT INTO chat_unsent_drafts (
    id,
    organization_id,
    project_id,
    owner,
    session_id,
    payload,
    revision,
    created_at,
    updated_at,
    expires_at
)
SELECT
    (
        substr(md5(organization_id::text || ':' || project_id::text || ':' || owner), 1, 8) || '-' ||
        substr(md5(organization_id::text || ':' || project_id::text || ':' || owner), 9, 4) || '-4' ||
        substr(md5(organization_id::text || ':' || project_id::text || ':' || owner), 14, 3) || '-8' ||
        substr(md5(organization_id::text || ':' || project_id::text || ':' || owner), 18, 3) || '-' ||
        substr(md5(organization_id::text || ':' || project_id::text || ':' || owner), 21, 12)
    )::uuid,
    organization_id,
    project_id,
    owner,
    CASE
        WHEN payload->>'sessionId' ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
        THEN (payload->>'sessionId')::uuid
        ELSE NULL
    END,
    payload,
    revision,
    updated_at,
    updated_at,
    updated_at + interval '30 days'
FROM chat_drafts
WHERE payload IS NOT NULL
  AND (
      length(btrim(COALESCE(payload->>'prompt', ''))) > 0
      OR length(btrim(COALESCE(payload->'settings'->>'systemPrompt', ''))) > 0
      OR (jsonb_typeof(payload->'attachments') = 'array' AND jsonb_array_length(payload->'attachments') > 0)
  )
ON CONFLICT (id) DO NOTHING;
