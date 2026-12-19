-- Support monthly workspace spending limits (with timezone-aware automatic
-- calendar-month reset while preserving existing cumulative limits) and allow
-- real platform administrators to configure workspace spending limits without
-- impersonating customer organization membership.
-- Also extend `vendor_onboarding_jobs.error_category` with `retail_pending` so
-- retail-publication-pending holds are never misclassified as missing
-- procurement pricing.

-- 1. Extend onboarding job error categories so retail-price holds are distinct
--    from missing procurement pricing.
ALTER TABLE vendor_onboarding_jobs
    DROP CONSTRAINT IF EXISTS vendor_onboarding_jobs_error_category_check;

ALTER TABLE vendor_onboarding_jobs
    ADD CONSTRAINT vendor_onboarding_jobs_error_category_check CHECK (
        error_category IS NULL OR error_category IN (
            'auth',
            'region_451',
            'quota',
            'timeout',
            'network',
            'coverage_regression',
            'pricing_missing',
            'retail_pending',
            'probe_uncertain',
            'duplicate_key',
            'unknown'
        )
    );

-- 2. Monthly workspace spending limits alongside existing cumulative limits.
ALTER TABLE customer_workspace_spending_limits
    ALTER COLUMN limit_nanos DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS monthly_limit_nanos BIGINT CHECK (monthly_limit_nanos IS NULL OR monthly_limit_nanos >= 0),
    ADD COLUMN IF NOT EXISTS monthly_timezone TEXT NOT NULL DEFAULT 'UTC' CHECK (char_length(monthly_timezone) BETWEEN 1 AND 64);

ALTER TABLE customer_workspace_spending_limits
    DROP CONSTRAINT IF EXISTS customer_workspace_spending_limits_has_cap;

ALTER TABLE customer_workspace_spending_limits
    ADD CONSTRAINT customer_workspace_spending_limits_has_cap
    CHECK (limit_nanos IS NOT NULL OR monthly_limit_nanos IS NOT NULL);

ALTER TABLE customer_workspace_limit_history
    ALTER COLUMN limit_nanos DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS monthly_limit_nanos BIGINT CHECK (monthly_limit_nanos IS NULL OR monthly_limit_nanos >= 0),
    ADD COLUMN IF NOT EXISTS monthly_timezone TEXT NOT NULL DEFAULT 'UTC' CHECK (char_length(monthly_timezone) BETWEEN 1 AND 64);

ALTER TABLE customer_workspace_limit_history
    DROP CONSTRAINT IF EXISTS customer_workspace_limit_history_has_cap;

ALTER TABLE customer_workspace_limit_history
    ADD CONSTRAINT customer_workspace_limit_history_has_cap
    CHECK (limit_nanos IS NOT NULL OR monthly_limit_nanos IS NOT NULL);

ALTER TABLE customer_workspace_limit_history
    DROP CONSTRAINT IF EXISTS customer_workspace_limit_history_actor_kind_check;

ALTER TABLE customer_workspace_limit_history
    ADD CONSTRAINT customer_workspace_limit_history_actor_kind_check
    CHECK (actor_kind IN ('unknown', 'installation', 'member', 'platform_admin'));

ALTER TABLE customer_workspace_limit_history
    DROP CONSTRAINT IF EXISTS valid_workspace_limit_actor;

ALTER TABLE customer_workspace_limit_history
    ADD CONSTRAINT valid_workspace_limit_actor CHECK (
        (actor_kind = 'unknown' AND actor_member_id IS NULL AND actor_name IS NULL)
        OR (actor_kind = 'installation' AND actor_member_id IS NULL AND actor_name IS NOT NULL)
        OR (actor_kind = 'member' AND actor_member_id IS NOT NULL AND actor_name IS NOT NULL)
        OR (actor_kind = 'platform_admin' AND actor_member_id IS NOT NULL AND actor_name IS NOT NULL)
    );

-- 3. Deterministic calendar-month period helpers and current-month committed spend.
CREATE OR REPLACE FUNCTION niu_workspace_month_start(
    p_timezone TEXT DEFAULT 'UTC',
    p_now TIMESTAMPTZ DEFAULT clock_timestamp()
) RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT date_trunc('month', p_now AT TIME ZONE COALESCE(NULLIF(p_timezone, ''), 'UTC'))
        AT TIME ZONE COALESCE(NULLIF(p_timezone, ''), 'UTC')
$$;

CREATE OR REPLACE FUNCTION niu_workspace_month_next(
    p_timezone TEXT DEFAULT 'UTC',
    p_now TIMESTAMPTZ DEFAULT clock_timestamp()
) RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT (date_trunc('month', p_now AT TIME ZONE COALESCE(NULLIF(p_timezone, ''), 'UTC')) + INTERVAL '1 month')
        AT TIME ZONE COALESCE(NULLIF(p_timezone, ''), 'UTC')
$$;

CREATE OR REPLACE FUNCTION niu_customer_workspace_monthly_committed(
    p_organization UUID,
    p_project UUID,
    p_account UUID,
    p_timezone TEXT DEFAULT 'UTC',
    p_now TIMESTAMPTZ DEFAULT clock_timestamp()
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    WITH bounds AS (
        SELECT niu_workspace_month_start(p_timezone, p_now) AS month_start
    )
    SELECT COALESCE((
        SELECT -SUM(e.amount_nanos) FROM customer_balance_entries e, bounds b
        WHERE e.organization_id = p_organization
          AND e.project_id = p_project
          AND e.account_id = p_account
          AND e.kind = 'charge'
          AND e.created_at >= b.month_start
    ), 0)
    - COALESCE((
        SELECT SUM(r.amount_nanos) FROM customer_balance_entries r
        JOIN customer_balance_entries c ON c.id = r.reverses_entry_id
        CROSS JOIN bounds b
        WHERE r.account_id = p_account
          AND r.kind = 'refund'
          AND c.organization_id = p_organization
          AND c.project_id = p_project
          AND c.kind = 'charge'
          AND c.created_at >= b.month_start
    ), 0)
    + COALESCE((
        SELECT SUM(GREATEST(r.amount_nanos, COALESCE(m.amount_nanos, 0)))
        FROM customer_balance_reservations r
        LEFT JOIN customer_media_charges m ON m.attempt_id = r.attempt_id
        JOIN customer_attempt_balance_accounts a ON a.attempt_id = r.attempt_id
        CROSS JOIN bounds b
        WHERE a.organization_id = p_organization
          AND a.project_id = p_project
          AND r.account_id = p_account
          AND r.released_at IS NULL
          AND r.created_at >= b.month_start
          AND NOT EXISTS (
              SELECT 1 FROM customer_balance_entries e
              WHERE e.attempt_id = r.attempt_id AND e.kind = 'charge'
          )
          AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, p_now)
    ), 0)
$$;

-- 4. Update workspace limit protection trigger to enforce both cumulative and
--    monthly lower bounds against already-committed usage.
CREATE OR REPLACE FUNCTION protect_customer_workspace_limit() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN RAISE EXCEPTION 'spending limits cannot be deleted'; END IF;
    PERFORM id FROM customer_balance_accounts WHERE id = NEW.account_id FOR NO KEY UPDATE;
    IF TG_OP = 'UPDATE' AND (ROW(NEW.organization_id, NEW.project_id, NEW.account_id, NEW.currency)
        IS DISTINCT FROM ROW(OLD.organization_id, OLD.project_id, OLD.account_id, OLD.currency)
        OR NEW.revision <> OLD.revision + 1) THEN
        RAISE EXCEPTION 'invalid spending limit revision' USING ERRCODE = '23514';
    END IF;
    IF TG_OP = 'INSERT' AND NEW.revision <> 1 THEN
        RAISE EXCEPTION 'invalid initial spending limit revision' USING ERRCODE = '23514';
    END IF;
    IF NEW.limit_nanos IS NULL AND NEW.monthly_limit_nanos IS NULL THEN
        RAISE EXCEPTION 'spending limit requires cumulative or monthly cap' USING ERRCODE = '23514';
    END IF;
    IF NEW.monthly_timezone <> 'UTC' AND NOT EXISTS (
        SELECT 1 FROM pg_timezone_names WHERE name = NEW.monthly_timezone
    ) THEN
        RAISE EXCEPTION 'invalid monthly spending limit timezone' USING ERRCODE = '23514';
    END IF;
    IF NEW.limit_nanos IS NOT NULL
       AND niu_customer_workspace_committed(NEW.organization_id, NEW.project_id, NEW.account_id) > NEW.limit_nanos THEN
        RAISE EXCEPTION 'spending limit below committed customer liability' USING ERRCODE = '23514';
    END IF;
    IF NEW.monthly_limit_nanos IS NOT NULL
       AND niu_customer_workspace_monthly_committed(NEW.organization_id, NEW.project_id, NEW.account_id, NEW.monthly_timezone) > NEW.monthly_limit_nanos THEN
        RAISE EXCEPTION 'monthly spending limit below committed customer liability' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

-- 5. Enforce BOTH cumulative and monthly workspace caps on reservation admission.
CREATE OR REPLACE FUNCTION enforce_customer_key_reservation() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    root UUID;
    maximum BIGINT;
    workspace UUID;
    workspace_maximum BIGINT;
    workspace_monthly_maximum BIGINT;
    workspace_monthly_tz TEXT;
BEGIN
    PERFORM id FROM customer_balance_accounts WHERE id = NEW.account_id FOR NO KEY UPDATE;
    SELECT project_id INTO workspace FROM customer_attempt_balance_accounts
        WHERE attempt_id = NEW.attempt_id AND organization_id = NEW.organization_id
          AND account_id = NEW.account_id AND currency = NEW.currency;
    SELECT limit_nanos, monthly_limit_nanos, monthly_timezone
        INTO workspace_maximum, workspace_monthly_maximum, workspace_monthly_tz
        FROM customer_workspace_spending_limits
        WHERE organization_id = NEW.organization_id AND project_id = workspace
          AND account_id = NEW.account_id AND currency = NEW.currency;
    IF workspace_maximum IS NOT NULL AND
        niu_customer_workspace_committed(NEW.organization_id, workspace, NEW.account_id) + NEW.amount_nanos > workspace_maximum THEN
        RAISE EXCEPTION 'customer workspace spending limit exceeded'
            USING ERRCODE = '23514', CONSTRAINT = 'customer_workspace_spending_limit_exceeded';
    END IF;
    IF workspace_monthly_maximum IS NOT NULL AND
        niu_customer_workspace_monthly_committed(NEW.organization_id, workspace, NEW.account_id, workspace_monthly_tz) + NEW.amount_nanos > workspace_monthly_maximum THEN
        RAISE EXCEPTION 'customer workspace monthly spending limit exceeded'
            USING ERRCODE = '23514', CONSTRAINT = 'customer_workspace_spending_limit_exceeded';
    END IF;

    root := niu_customer_attempt_spending_root(NEW.attempt_id);
    IF workspace IS NULL THEN
        SELECT project_id INTO workspace FROM attempts WHERE id = NEW.attempt_id;
    END IF;
    IF root IS NULL AND EXISTS(SELECT 1 FROM customer_key_spending_limits
        WHERE organization_id = NEW.organization_id AND project_id = workspace
          AND account_id = NEW.account_id AND limit_nanos IS NOT NULL) THEN
        RAISE EXCEPTION 'key attribution required for bounded spending'
            USING ERRCODE = '23514', CONSTRAINT = 'key_attribution_required_for_bounded_spending';
    END IF;
    SELECT limit_nanos INTO maximum FROM customer_key_spending_limits
        WHERE organization_id = NEW.organization_id AND spending_root_id = root AND account_id = NEW.account_id;
    IF maximum IS NOT NULL AND niu_customer_key_committed(root, NEW.account_id) + NEW.amount_nanos > maximum THEN
        RAISE EXCEPTION 'customer key spending limit exceeded'
            USING ERRCODE = '23514', CONSTRAINT = 'customer_key_spending_limit_exceeded';
    END IF;
    PERFORM set_config('niu.verified_workspace_reservation_attempt', NEW.attempt_id::text, true);
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION enforce_customer_workspace_reservation() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    workspace UUID;
    maximum BIGINT;
    monthly_maximum BIGINT;
    monthly_tz TEXT;
BEGIN
    IF current_setting('niu.verified_workspace_reservation_attempt', true) = NEW.attempt_id::text THEN
        PERFORM set_config('niu.verified_workspace_reservation_attempt', '', true);
        RETURN NEW;
    END IF;
    PERFORM id FROM customer_balance_accounts WHERE id = NEW.account_id FOR NO KEY UPDATE;
    SELECT project_id INTO workspace FROM customer_attempt_balance_accounts
        WHERE attempt_id = NEW.attempt_id AND organization_id = NEW.organization_id
          AND account_id = NEW.account_id AND currency = NEW.currency;
    SELECT limit_nanos, monthly_limit_nanos, monthly_timezone
        INTO maximum, monthly_maximum, monthly_tz
        FROM customer_workspace_spending_limits
        WHERE organization_id = NEW.organization_id AND project_id = workspace
          AND account_id = NEW.account_id AND currency = NEW.currency;
    IF maximum IS NOT NULL AND
        niu_customer_workspace_committed(NEW.organization_id, workspace, NEW.account_id) + NEW.amount_nanos > maximum THEN
        RAISE EXCEPTION 'customer workspace spending limit exceeded'
            USING ERRCODE = '23514', CONSTRAINT = 'customer_workspace_spending_limit_exceeded';
    END IF;
    IF monthly_maximum IS NOT NULL AND
        niu_customer_workspace_monthly_committed(NEW.organization_id, workspace, NEW.account_id, monthly_tz) + NEW.amount_nanos > monthly_maximum THEN
        RAISE EXCEPTION 'customer workspace monthly spending limit exceeded'
            USING ERRCODE = '23514', CONSTRAINT = 'customer_workspace_spending_limit_exceeded';
    END IF;
    RETURN NEW;
END;
$$;

-- 6. Audit real platform administrators distinctly from organization members
--    without granting customer organization membership.
CREATE OR REPLACE FUNCTION record_customer_workspace_limit_revision() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    actor TEXT;
    member UUID;
    display_name TEXT;
    kind TEXT := 'unknown';
BEGIN
    actor := NULLIF(current_setting('niu.workspace_limit_actor', true), '');
    IF actor = 'installation' THEN
        kind := 'installation';
        display_name := 'Installation administrator';
    ELSIF actor LIKE 'platform_admin:%' THEN
        member := substring(actor FROM 16)::UUID;
        SELECT name INTO display_name FROM admin_operators
            WHERE id = member AND platform_admin = TRUE AND revoked_at IS NULL;
        IF display_name IS NULL THEN
            RAISE EXCEPTION 'invalid workspace limit actor' USING ERRCODE = '23514';
        END IF;
        kind := 'platform_admin';
    ELSIF actor IS NOT NULL THEN
        member := actor::UUID;
        SELECT name INTO display_name FROM admin_operators
            WHERE id = member AND role = 'owner' AND revoked_at IS NULL
              AND organization_id = NEW.organization_id
              AND (project_id IS NULL OR project_id = NEW.project_id);
        IF display_name IS NULL THEN
            RAISE EXCEPTION 'invalid workspace limit actor' USING ERRCODE = '23514';
        END IF;
        kind := 'member';
    END IF;
    INSERT INTO customer_workspace_limit_history(
        organization_id, project_id, currency, revision,
        limit_nanos, monthly_limit_nanos, monthly_timezone,
        recorded_at, source, actor_kind, actor_member_id, actor_name
    ) VALUES (
        NEW.organization_id, NEW.project_id, NEW.currency, NEW.revision,
        NEW.limit_nanos, NEW.monthly_limit_nanos, NEW.monthly_timezone,
        clock_timestamp(), 'configuration', kind, member, display_name
    );
    RETURN NEW;
END;
$$;
