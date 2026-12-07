-- Two-tier platform administration: distinguish Root Administrators (who own
-- administrator delegation and default to admin-first browser login) from
-- delegated Platform Administrators (daily operations without delegation rights).
ALTER TABLE admin_operators
    ADD COLUMN root_admin boolean NOT NULL DEFAULT false;

ALTER TABLE admin_operators
    ADD CONSTRAINT admin_operators_root_implies_platform_admin
    CHECK (NOT root_admin OR platform_admin);

-- Backfill existing deployments: promote the earliest active, non-demo platform
-- administrator (preferring password-enabled accounts) to root administrator.
WITH initial_root AS (
    SELECT o.id
    FROM admin_operators o
    LEFT JOIN account_memberships m ON m.operator_id = o.id
    LEFT JOIN member_password_credentials c_direct ON c_direct.operator_id = o.id
    LEFT JOIN member_password_credentials c_ident ON c_ident.operator_id = COALESCE(m.identity_id, o.id)
    WHERE o.platform_admin
      AND o.revoked_at IS NULL
      AND COALESCE(lower(COALESCE(c_direct.email, c_ident.email)), '') <> 'demo@niu.io'
    ORDER BY (COALESCE(c_direct.operator_id, c_ident.operator_id) IS NOT NULL) DESC,
             o.created_at ASC,
             o.id ASC
    LIMIT 1
)
UPDATE admin_operators o
SET root_admin = true
FROM initial_root r
WHERE o.id = r.id;

-- Extend the immutable platform administrator audit journal with the acting
-- operator, affected role level, and optional operator-supplied reason.
ALTER TABLE platform_admin_events
    ADD COLUMN actor_operator_id uuid REFERENCES admin_operators(id) ON DELETE SET NULL,
    ADD COLUMN role_level text NOT NULL DEFAULT 'platform_admin'
        CHECK (role_level IN ('platform_admin', 'root_admin')),
    ADD COLUMN reason text CHECK (reason IS NULL OR char_length(reason) <= 240);

ALTER TABLE platform_admin_events
    DROP CONSTRAINT IF EXISTS platform_admin_events_actor_kind_check;

ALTER TABLE platform_admin_events
    ADD CONSTRAINT platform_admin_events_actor_kind_check
    CHECK (actor_kind IN ('database_administrator', 'installation', 'root_admin'));
