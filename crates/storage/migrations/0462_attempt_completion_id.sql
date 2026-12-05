-- Persist returned completion identifiers (`chatcmpl-...`, `resp_...`, `msg_...`)
-- on attempts for OpenRouter/OpenAI generation lookup parity, and add soft-delete
-- tombstones for workspace event subscriptions and evaluations while preserving
-- immutable audit history and foreign keys.

ALTER TABLE attempts ADD COLUMN IF NOT EXISTS completion_id TEXT;

CREATE INDEX IF NOT EXISTS attempts_scope_completion_id_idx
    ON attempts (organization_id, project_id, completion_id)
    WHERE completion_id IS NOT NULL;

ALTER TABLE workspace_event_subscriptions
    ADD COLUMN IF NOT EXISTS deleted_at TIMESTAMPTZ;

DO $$
DECLARE
    slug_constraint TEXT;
BEGIN
    SELECT c.conname
    INTO slug_constraint
    FROM pg_constraint c
    JOIN pg_class t ON t.oid = c.conrelid
    WHERE t.relname = 'workspace_event_subscriptions'
      AND c.contype = 'u'
      AND pg_get_constraintdef(c.oid) = 'UNIQUE (organization_id, project_id, slug)';
    IF slug_constraint IS NOT NULL THEN
        EXECUTE format('ALTER TABLE workspace_event_subscriptions DROP CONSTRAINT %I', slug_constraint);
    END IF;
END;
$$;

CREATE UNIQUE INDEX IF NOT EXISTS workspace_event_subscriptions_active_slug_uidx
    ON workspace_event_subscriptions (organization_id, project_id, slug)
    WHERE deleted_at IS NULL;

ALTER TABLE workspace_event_subscription_history
    ALTER COLUMN actor_key_id DROP NOT NULL;

ALTER TABLE workspace_evaluations
    ADD COLUMN IF NOT EXISTS deleted_at TIMESTAMPTZ;

ALTER TABLE workspace_evaluation_history
    ALTER COLUMN actor_key_id DROP NOT NULL;

-- Allow explicit workspace-wide activity read delegation (`activity:read`) so
-- `/v1/generations` defaults to caller-key scoping unless explicitly granted.
DO $$
DECLARE
    constraint_record RECORD;
BEGIN
    FOR constraint_record IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'agent_authorizations'::regclass
          AND contype = 'c'
          AND (
              pg_get_constraintdef(oid) LIKE '%requested_capabilities%'
              OR pg_get_constraintdef(oid) LIKE '%approved_capabilities%'
          )
    LOOP
        EXECUTE format(
            'ALTER TABLE agent_authorizations DROP CONSTRAINT %I',
            constraint_record.conname
        );
    END LOOP;
    FOR constraint_record IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'agent_key_capabilities'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%capability%'
    LOOP
        EXECUTE format(
            'ALTER TABLE agent_key_capabilities DROP CONSTRAINT %I',
            constraint_record.conname
        );
    END LOOP;
END;
$$;

ALTER TABLE agent_authorizations
    ADD CONSTRAINT agent_authorizations_requested_capabilities_check
        CHECK (
            cardinality(requested_capabilities) <= 7
            AND requested_capabilities <@ ARRAY[
                'pools:read',
                'pools:write',
                'events:read',
                'events:write',
                'evaluations:read',
                'evaluations:write',
                'activity:read'
            ]::text[]
        ),
    ADD CONSTRAINT agent_authorizations_approved_capabilities_check
        CHECK (
            approved_capabilities IS NULL
            OR (
                cardinality(approved_capabilities) <= 7
                AND approved_capabilities <@ ARRAY[
                    'pools:read',
                    'pools:write',
                    'events:read',
                    'events:write',
                    'evaluations:read',
                    'evaluations:write',
                    'activity:read'
                ]::text[]
            )
        );

ALTER TABLE agent_key_capabilities
    ADD CONSTRAINT agent_key_capabilities_capability_check
        CHECK (
            capability IN (
                'pools:read',
                'pools:write',
                'events:read',
                'events:write',
                'evaluations:read',
                'evaluations:write',
                'activity:read'
            )
        );
