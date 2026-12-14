-- Direct workspace-session invocation audit & transactional revocation enforcement (P0 .79).
--
-- Authenticated workspace members with write permission can invoke models in their
-- authorized workspace using their active session without creating, selecting, or
-- storing a workspace API key, and without silently minting any long-lived key.
--
-- Security & audit invariants:
-- 1. `api_keys` is NEVER touched for session invocations (`attempts.api_key_id IS NULL`).
-- 2. Every session attempt durably records `session_operator_id`, `session_id`, and
--    `session_actor` on `attempts`.
-- 3. Dispatch atomically re-locks `projects`, `admin_operators`, and `admin_sessions`
--    (`FOR SHARE`) to enforce operator revocation, session revocation/expiry, role
--    downgrade (`owner`/`admin` only), and exact organization/project boundary.
-- 4. All workspace guardrails, input detectors, customer balance holds, workspace
--    spending limits, provider earnings, and customer charges continue to apply.

ALTER TABLE attempts
    ADD COLUMN IF NOT EXISTS session_operator_id UUID REFERENCES admin_operators(id),
    ADD COLUMN IF NOT EXISTS session_id UUID REFERENCES admin_sessions(id),
    ADD COLUMN IF NOT EXISTS session_actor TEXT;

CREATE INDEX IF NOT EXISTS attempts_workspace_session_operator_idx
    ON attempts (organization_id, project_id, session_operator_id, created_at DESC)
    WHERE session_operator_id IS NOT NULL;

ALTER TABLE inspected_guardrail_bindings
    ALTER COLUMN key_id DROP NOT NULL;

ALTER TABLE dispatch_guardrail_rejections
    ALTER COLUMN key_id DROP NOT NULL;

ALTER TABLE guardrail_preparation_denials
    ALTER COLUMN key_id DROP NOT NULL;

ALTER TABLE input_detector_decisions
    ALTER COLUMN key_id DROP NOT NULL;

ALTER TABLE gateway_retry_policies
    ALTER COLUMN key_id DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS session_operator_id UUID REFERENCES admin_operators(id),
    ADD COLUMN IF NOT EXISTS session_id UUID REFERENCES admin_sessions(id);

-- Keep input detector binding check NULL-safe for workspace-session attempts where
-- both `d.key_id` and `NEW.api_key_id` are NULL.
CREATE OR REPLACE FUNCTION niu_check_input_detector_bindings() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    policy JSONB;
    detector JSONB;
    binding inspected_guardrail_bindings%ROWTYPE;
BEGIN
    IF OLD.execution <> 'not_sent' OR NEW.execution <> 'may_have_executed' THEN
        RETURN NEW;
    END IF;
    SELECT * INTO binding FROM inspected_guardrail_bindings
      WHERE organization_id = NEW.organization_id
        AND project_id = NEW.project_id
        AND attempt_id = NEW.id;
    FOR policy IN
      SELECT r.policy
        FROM workspace_guardrail_heads h
        JOIN workspace_guardrail_revisions r USING (organization_id, project_id, revision)
       WHERE h.organization_id = NEW.organization_id
         AND h.project_id = NEW.project_id
      UNION ALL
      SELECT r.policy
        FROM key_guardrail_assignments a
        JOIN workspace_guardrail_revisions r
          ON r.organization_id = a.organization_id
         AND r.project_id = a.project_id
         AND r.revision = a.policy_revision
       WHERE a.organization_id = NEW.organization_id
         AND a.project_id = NEW.project_id
         AND a.key_id = NEW.api_key_id
    LOOP
      FOR detector IN SELECT value FROM jsonb_array_elements(COALESCE(policy->'input_detectors', '[]'::jsonb)) LOOP
        IF detector->>'consent_to_external_processing' IS DISTINCT FROM 'true' OR NOT EXISTS (
          SELECT 1
            FROM input_detector_decisions d
           WHERE d.id = ANY(binding.input_detector_decision_ids)
             AND d.organization_id = NEW.organization_id
             AND d.project_id = NEW.project_id
             AND d.key_id IS NOT DISTINCT FROM NEW.api_key_id
             AND d.workspace_revision IS NOT DISTINCT FROM binding.workspace_revision
             AND d.key_policy_revision IS NOT DISTINCT FROM binding.key_policy_revision
             AND d.key_assignment_revision IS NOT DISTINCT FROM binding.key_assignment_revision
             AND d.detector_name = detector->>'detector'
             AND d.configuration_fingerprint = detector->>'configuration_fingerprint'
             AND d.outcome = 'clear'
        ) THEN
          RAISE EXCEPTION 'required detector inspection missing'
            USING ERRCODE = 'P0010',
                  DETAIL = niu_guardrail_rejection_detail(
                      NEW.organization_id, NEW.project_id, NEW.api_key_id, 'input_binding_missing'
                  );
        END IF;
      END LOOP;
    END LOOP;
    RETURN NEW;
END;
$$;

-- Transactional re-verification of an authenticated workspace session at dispatch time.
CREATE OR REPLACE FUNCTION public.niu_assert_session_invocation_authorized(
    p_organization_id UUID,
    p_project_id UUID,
    p_operator_id UUID,
    p_session_id UUID,
    p_session_actor TEXT
) RETURNS void
LANGUAGE plpgsql
AS $$
BEGIN
    PERFORM p.id
      FROM projects p
     WHERE p.organization_id = p_organization_id
       AND p.id = p_project_id
     FOR SHARE OF p;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'session workspace is unauthorized';
    END IF;

    IF p_operator_id IS NOT NULL THEN
        IF p_session_id IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'operator session is missing';
        END IF;
        PERFORM o.id
          FROM admin_operators o
          JOIN admin_sessions s ON s.operator_id = o.id
         WHERE o.id = p_operator_id
           AND s.id = p_session_id
           AND o.revoked_at IS NULL
           AND s.revoked_at IS NULL
           AND s.expires_at_unix > extract(epoch FROM clock_timestamp())::bigint
           AND o.role IN ('owner', 'admin')
           AND o.organization_id = p_organization_id
           AND (o.project_id IS NULL OR o.project_id = p_project_id)
         FOR SHARE OF o, s;
        IF NOT FOUND THEN
            RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'session is unauthorized';
        END IF;
    ELSIF p_session_actor IS DISTINCT FROM 'installation' THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'session actor is unauthorized';
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION public.niu_reserve_and_dispatch_gateway_session(
    p_organization_id UUID,
    p_project_id UUID,
    p_operator_id UUID,
    p_session_id UUID,
    p_session_actor TEXT,
    p_attempt_id UUID,
    p_price_revision_id UUID,
    p_resource_id TEXT,
    p_offer_revision TEXT,
    p_prompt_bound BIGINT,
    p_completion_bound BIGINT
) RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
    account_eligible BOOLEAN;
    attempt_row RECORD;
    price_row RECORD;
    computed_amount NUMERIC;
    changed BIGINT;
    is_customer_funded BOOLEAN;
BEGIN
    IF p_prompt_bound < 0 OR p_completion_bound < 0 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0009', MESSAGE = 'invalid token bound';
    END IF;

    PERFORM pg_advisory_xact_lock(
        hashtextextended('niu-guardrails:' || p_organization_id::text || ':' || p_project_id::text, 0)
    );

    -- Re-verify workspace existence, operator role/scope, and session liveness before allocating funds.
    PERFORM public.niu_assert_session_invocation_authorized(
        p_organization_id, p_project_id, p_operator_id, p_session_id, p_session_actor
    );

    SELECT a.health = 'ready'
           AND a.refresh_owner IS NULL
           AND a.credential_revision = s.credential_revision
      INTO account_eligible
      FROM account_assignments s
      JOIN supplier_accounts a
        ON a.organization_id = s.organization_id
       AND a.project_id = s.project_id
       AND a.id = s.account_id
     WHERE s.organization_id = p_organization_id
       AND s.project_id = p_project_id
       AND s.attempt_id = p_attempt_id
     FOR SHARE OF s, a;
    IF FOUND AND account_eligible IS DISTINCT FROM TRUE THEN
        RAISE EXCEPTION USING ERRCODE = 'P0007', MESSAGE = 'supplier account is unavailable';
    END IF;

    SELECT a.execution, a.resource_id, a.offer_revision, o.model_alias
      INTO attempt_row
      FROM attempts a
      JOIN operations o
        ON o.organization_id = a.organization_id
       AND o.project_id = a.project_id
       AND o.id = a.operation_id
     WHERE a.organization_id = p_organization_id
       AND a.project_id = p_project_id
       AND a.id = p_attempt_id
       AND o.model_alias = p_resource_id
     FOR UPDATE OF a;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt does not exist';
    END IF;
    IF attempt_row.execution <> 'not_sent'
       OR attempt_row.resource_id <> p_resource_id
       OR attempt_row.offer_revision <> p_offer_revision THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt conflicts with admission';
    END IF;

    SELECT currency, cash_prompt_rate, cash_completion_rate
      INTO price_row
      FROM price_revisions
     WHERE organization_id = p_organization_id
       AND project_id = p_project_id
       AND id = p_price_revision_id
       AND resource_id = p_resource_id
       AND offer_revision = p_offer_revision;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'price revision does not match route';
    END IF;

    IF EXISTS (SELECT 1 FROM cost_reservations WHERE attempt_id = p_attempt_id) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt already has a reservation';
    END IF;

    computed_amount := ceil((
        price_row.cash_prompt_rate::NUMERIC * p_prompt_bound::NUMERIC
        + price_row.cash_completion_rate::NUMERIC * p_completion_bound::NUMERIC
    ) / 1000000);
    IF computed_amount > 9223372036854775807::NUMERIC THEN
        RAISE EXCEPTION USING ERRCODE = 'P0009', MESSAGE = 'reservation exceeds supported amount';
    END IF;

    is_customer_funded := EXISTS (
        SELECT 1 FROM customer_balance_accounts
         WHERE organization_id = p_organization_id
           AND currency = price_row.currency
    ) OR EXISTS (
        SELECT 1 FROM customer_unit_reservations
         WHERE attempt_id = p_attempt_id
    );

    IF is_customer_funded THEN
        INSERT INTO project_budgets (organization_id, project_id, currency, limit_nanos)
        VALUES (p_organization_id, p_project_id, price_row.currency, 9223372036854775807)
        ON CONFLICT (organization_id, project_id) DO NOTHING;

        UPDATE project_budgets
           SET currency = price_row.currency,
               limit_nanos = 9223372036854775807,
               spent_nanos = 0
         WHERE organization_id = p_organization_id
           AND project_id = p_project_id
           AND currency <> price_row.currency
           AND reserved_nanos = 0;
    END IF;

    UPDATE project_budgets
       SET reserved_nanos = reserved_nanos + computed_amount::BIGINT
     WHERE organization_id = p_organization_id
       AND project_id = p_project_id
       AND currency = price_row.currency
       AND limit_nanos::NUMERIC - spent_nanos::NUMERIC - reserved_nanos::NUMERIC >= computed_amount;
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed <> 1 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0039', MESSAGE = 'platform procurement is unavailable';
    END IF;

    INSERT INTO cost_reservations
        (attempt_id, organization_id, project_id, price_revision_id,
         reserved_nanos, prompt_bound, completion_bound)
    VALUES
        (p_attempt_id, p_organization_id, p_project_id, p_price_revision_id,
         computed_amount::BIGINT, p_prompt_bound, p_completion_bound);

    UPDATE attempts a
       SET execution = 'may_have_executed',
           dispatched_at = clock_timestamp(),
           api_key_id = NULL,
           session_operator_id = p_operator_id,
           session_id = p_session_id,
           session_actor = p_session_actor
     WHERE a.organization_id = p_organization_id
       AND a.project_id = p_project_id
       AND a.id = p_attempt_id
       AND a.execution = 'not_sent'
       AND NOT EXISTS (
           SELECT 1 FROM account_assignments s
            WHERE s.organization_id = p_organization_id
              AND s.project_id = p_project_id
              AND s.attempt_id = a.id
              AND s.state <> 'held'
       )
       AND EXISTS (
           SELECT 1 FROM cost_reservations r
            WHERE r.organization_id = p_organization_id
              AND r.project_id = p_project_id
              AND r.attempt_id = a.id
              AND r.state = 'held'
       );
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed <> 1 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt changed during admission';
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION public.niu_reserve_and_dispatch_gateway_session_audited(
    p_organization_id UUID,
    p_project_id UUID,
    p_operator_id UUID,
    p_session_id UUID,
    p_session_actor TEXT,
    p_attempt_id UUID,
    p_price_revision_id UUID,
    p_resource_id TEXT,
    p_offer_revision TEXT,
    p_prompt_bound BIGINT,
    p_completion_bound BIGINT
) RETURNS BIGINT
LANGUAGE plpgsql
VOLATILE
AS $$
DECLARE
    rejection TEXT;
    metadata JSONB;
BEGIN
    BEGIN
        PERFORM public.niu_reserve_and_dispatch_gateway_session(
            p_organization_id, p_project_id, p_operator_id, p_session_id, p_session_actor,
            p_attempt_id, p_price_revision_id, p_resource_id, p_offer_revision,
            p_prompt_bound, p_completion_bound
        );
        RETURN 1;
    EXCEPTION
        WHEN SQLSTATE 'P0010' THEN
            GET STACKED DIAGNOSTICS rejection = PG_EXCEPTION_DETAIL;
            metadata := rejection::jsonb;
            INSERT INTO dispatch_guardrail_rejections(
                organization_id, project_id, attempt_id, key_id, reason,
                workspace_revision, key_policy_revision, key_assignment_revision
            )
            VALUES (
                p_organization_id, p_project_id, p_attempt_id, NULL, metadata->>'reason',
                (metadata->>'workspace_revision')::BIGINT,
                (metadata->>'key_policy_revision')::BIGINT,
                (metadata->>'key_assignment_revision')::BIGINT
            );
            RETURN -1;
    END;
END;
$$;

CREATE OR REPLACE FUNCTION public.niu_mark_dispatched_session_with_guardrail_audit(
    p_organization_id UUID,
    p_project_id UUID,
    p_attempt_id UUID,
    p_operator_id UUID,
    p_session_id UUID,
    p_session_actor TEXT
) RETURNS BIGINT
LANGUAGE plpgsql
AS $$
DECLARE
    changed BIGINT;
    rejection TEXT;
    metadata JSONB;
BEGIN
    BEGIN
        UPDATE attempts a
           SET execution = 'may_have_executed',
               dispatched_at = clock_timestamp(),
               api_key_id = NULL,
               session_operator_id = p_operator_id,
               session_id = p_session_id,
               session_actor = p_session_actor
          FROM operations o
         WHERE a.organization_id = p_organization_id
           AND a.project_id = p_project_id
           AND a.id = p_attempt_id
           AND a.execution = 'not_sent'
           AND o.id = a.operation_id
           AND NOT EXISTS (
               SELECT 1 FROM account_assignments s
                WHERE s.attempt_id = a.id AND s.state <> 'held'
           )
           AND (
               NOT EXISTS (
                   SELECT 1 FROM project_budgets b
                    WHERE b.organization_id = p_organization_id AND b.project_id = p_project_id
               )
               OR EXISTS (
                   SELECT 1 FROM cost_reservations r
                    WHERE r.attempt_id = a.id AND r.state = 'held'
               )
               OR EXISTS (
                   SELECT 1 FROM personal_attempt_routes personal
                    WHERE personal.attempt_id = a.id
               )
           );
        GET DIAGNOSTICS changed = ROW_COUNT;
        RETURN changed;
    EXCEPTION
        WHEN SQLSTATE 'P0010' THEN
            GET STACKED DIAGNOSTICS rejection = PG_EXCEPTION_DETAIL;
            metadata := rejection::jsonb;
            INSERT INTO dispatch_guardrail_rejections(
                organization_id, project_id, attempt_id, key_id, reason,
                workspace_revision, key_policy_revision, key_assignment_revision
            )
            VALUES (
                p_organization_id, p_project_id, p_attempt_id, NULL, metadata->>'reason',
                (metadata->>'workspace_revision')::BIGINT,
                (metadata->>'key_policy_revision')::BIGINT,
                (metadata->>'key_assignment_revision')::BIGINT
            );
            RETURN -1;
    END;
END;
$$;
