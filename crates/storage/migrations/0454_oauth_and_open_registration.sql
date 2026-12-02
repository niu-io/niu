-- Widen account registration policy to support instant self-serve ('open') sign-up
-- alongside 'disabled' and 'approval_required' (Limited Preview), and add durable
-- identity email / OAuth2 external identity & PKCE login state storage.

ALTER TABLE platform_registration_policy
    DROP CONSTRAINT IF EXISTS platform_registration_policy_mode_check;
ALTER TABLE platform_registration_policy
    ADD CONSTRAINT platform_registration_policy_mode_check
    CHECK (mode IN ('disabled', 'approval_required', 'open'));

ALTER TABLE platform_registration_policy_events
    DROP CONSTRAINT IF EXISTS platform_registration_policy_events_mode_check;
ALTER TABLE platform_registration_policy_events
    ADD CONSTRAINT platform_registration_policy_events_mode_check
    CHECK (mode IN ('disabled', 'approval_required', 'open'));

ALTER TABLE account_identities
    ADD COLUMN IF NOT EXISTS email TEXT CHECK (
        email IS NULL
        OR (
            email = lower(email)
            AND email = btrim(email)
            AND char_length(email) BETWEEN 3 AND 254
        )
    ),
    ADD COLUMN IF NOT EXISTS email_verified_at TIMESTAMPTZ;

-- Backfill identity email from existing password credentials when unambiguous.
UPDATE account_identities ai
SET email = src.email
FROM (
    SELECT DISTINCT ON (identity_id) identity_id, email
    FROM (
        SELECT COALESCE(m.identity_id, c.operator_id) AS identity_id,
               c.email,
               (c.operator_id = COALESCE(m.identity_id, c.operator_id)) AS is_primary
        FROM member_password_credentials c
        LEFT JOIN account_memberships m ON m.operator_id = c.operator_id
    ) candidates
    ORDER BY identity_id, is_primary DESC, email ASC
) src
WHERE ai.id = src.identity_id
  AND ai.email IS NULL
  AND NOT EXISTS (
      SELECT 1 FROM account_identities other WHERE other.email = src.email
  );

CREATE UNIQUE INDEX IF NOT EXISTS account_identities_email_unique_idx
    ON account_identities (email)
    WHERE email IS NOT NULL;

CREATE TABLE IF NOT EXISTS external_identities (
    provider TEXT NOT NULL CHECK (provider IN ('github', 'google')),
    subject TEXT NOT NULL CHECK (
        subject = btrim(subject)
        AND char_length(subject) BETWEEN 1 AND 255
    ),
    identity_id UUID NOT NULL REFERENCES account_identities(id) ON DELETE CASCADE,
    email TEXT CHECK (
        email IS NULL
        OR (
            email = lower(email)
            AND email = btrim(email)
            AND char_length(email) BETWEEN 3 AND 254
        )
    ),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    last_login_at TIMESTAMPTZ,
    PRIMARY KEY (provider, subject)
);

CREATE INDEX IF NOT EXISTS external_identities_identity_idx
    ON external_identities (identity_id);

-- Short-lived server-side PKCE & state records bound to an HttpOnly state cookie.
CREATE TABLE IF NOT EXISTS oauth_login_states (
    state_hash BYTEA PRIMARY KEY CHECK (octet_length(state_hash) = 32),
    provider TEXT NOT NULL CHECK (provider IN ('github', 'google')),
    pkce_verifier TEXT NOT NULL CHECK (char_length(pkce_verifier) BETWEEN 43 AND 128),
    return_to TEXT NOT NULL CHECK (
        char_length(return_to) BETWEEN 1 AND 512
        AND left(return_to, 1) = '/'
    ),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS oauth_login_states_expires_idx
    ON oauth_login_states (expires_at);
