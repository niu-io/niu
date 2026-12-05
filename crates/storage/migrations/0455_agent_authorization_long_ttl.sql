-- Allow coding-agent /connect credentials to use practical developer lifetimes
-- (up to 365 days or non-expiring until manually revoked) rather than forcing
-- daily re-authorization at 24 hours.
DO $$
DECLARE
    constraint_record RECORD;
BEGIN
    FOR constraint_record IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'agent_authorizations'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%credential_ttl_seconds%'
    LOOP
        EXECUTE format(
            'ALTER TABLE agent_authorizations DROP CONSTRAINT %I',
            constraint_record.conname
        );
    END LOOP;
END $$;

ALTER TABLE agent_authorizations
    ADD CONSTRAINT agent_authorizations_credential_ttl_seconds_check
        CHECK (
            credential_ttl_seconds IS NULL
            OR credential_ttl_seconds BETWEEN 60 AND 31536000
        ),
    ADD CONSTRAINT agent_authorizations_approved_scope_check
        CHECK (
            state NOT IN ('approved', 'consumed')
            OR (
                organization_id IS NOT NULL
                AND project_id IS NOT NULL
                AND approved_models IS NOT NULL
                AND cardinality(approved_models) > 0
                AND approved_by IS NOT NULL
            )
        );
