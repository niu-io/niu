-- Track transactional email delivery status on member invitations.
-- Expand-only column with safe default so rolling upgrades remain compatible.
ALTER TABLE member_invitations
    ADD COLUMN IF NOT EXISTS delivery_status TEXT NOT NULL DEFAULT 'not_configured'
    CHECK (delivery_status IN ('not_configured', 'sent', 'failed'));
