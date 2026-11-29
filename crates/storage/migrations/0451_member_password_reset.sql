-- Single-use, expiring password reset links issued by an authorized administrator or owner.
-- Only the SHA-256 digest of the link secret is stored; an unredeemed link never survives re-issuance.
CREATE TABLE member_password_reset_tokens (
    token_hash BYTEA PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    operator_id UUID NOT NULL REFERENCES admin_operators(id),
    expires_at_unix BIGINT NOT NULL CHECK (expires_at_unix > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    used_at TIMESTAMPTZ
);
CREATE INDEX member_password_reset_tokens_operator ON member_password_reset_tokens (operator_id) WHERE used_at IS NULL;

ALTER TABLE operator_audit_events DROP CONSTRAINT operator_audit_events_action_check;
ALTER TABLE operator_audit_events ADD CONSTRAINT operator_audit_events_action_check CHECK (
 action IN ('operator_created','session_created','session_revoked','operator_revoked','password_changed','password_login_succeeded','role_changed','password_reset_issued')
);
ALTER TABLE operator_audit_events DROP CONSTRAINT operator_audit_events_check1;
ALTER TABLE operator_audit_events ADD CONSTRAINT operator_audit_events_check1 CHECK (
 (action IN ('session_created','session_revoked','password_login_succeeded') AND target_session_id IS NOT NULL)
 OR (action IN ('operator_created','operator_revoked','password_changed','role_changed','password_reset_issued') AND target_session_id IS NULL)
);
