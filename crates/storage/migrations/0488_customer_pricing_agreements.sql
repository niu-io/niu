-- BD1 (.139): Persisted negotiated customer pricing agreements with explicit provenance and
-- layering priority so temporary overrides never destroy or fragment underlying long-term
-- agreements, and cancelling a temporary override atomically restores the exact underlying
-- effective rate (never reverting to 100% standard price when an underlying agreement applies).
CREATE TABLE platform_customer_pricing_agreements (
    id UUID PRIMARY KEY,
    head_id UUID NOT NULL REFERENCES platform_retail_price_heads(id),
    customer_organization_id UUID NOT NULL REFERENCES organizations(id),
    baseline_revision UUID NOT NULL,
    schedule JSONB NOT NULL CHECK (jsonb_typeof(schedule) = 'object'),
    effective_from BIGINT NOT NULL CHECK (effective_from BETWEEN 0 AND 253402300799),
    effective_until BIGINT NOT NULL CHECK (effective_until BETWEEN 1 AND 253402300799 AND effective_until > effective_from),
    priority BIGINT NOT NULL,
    reason TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'cancelled', 'superseded')),
    cancelled_at_epoch BIGINT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (head_id, baseline_revision) REFERENCES platform_retail_standard_revisions(head_id, id)
);

CREATE INDEX platform_customer_pricing_agreements_lookup_idx
    ON platform_customer_pricing_agreements (head_id, customer_organization_id, status, priority DESC, id DESC);

-- Reconstruct proven split agreements from legacy a494727d transactions using durable
-- change references (`platform_retail_price_changes` + `platform_retail_promotion_retirements`):
-- ONLY when the exact same DB transaction (`created_at`, `actor`, consecutive `version`s)
-- retired `p_orig` with `'Replaced: ' || c_ov.reason`, published matching prefix/tail
-- fragments (`baseline_revision`, `schedule`, `reason`, exact endpoints) alongside `p_ov`,
-- and neither fragment was separately cancelled/modified. Never merge merely by equal
-- rates, text, or dates.
DO $$
DECLARE
    now_epoch BIGINT := floor(extract(epoch FROM clock_timestamp()))::bigint;
    rec RECORD;
    cur_version BIGINT;
    restore_from BIGINT;
    rev_id UUID;
    idem_key UUID;
    has_other_overlap BOOLEAN;
    cutoff BIGINT;
BEGIN
    CREATE TEMP TABLE _bd1_consumed_legacy_promos (
        promotion_id UUID PRIMARY KEY
    ) ON COMMIT DROP;

    FOR rec IN
        SELECT
            p_orig.id AS orig_id,
            p_orig.head_id,
            p_orig.customer_organization_id,
            p_orig.baseline_revision AS orig_baseline,
            p_orig.schedule AS orig_schedule,
            p_orig.effective_from AS orig_from,
            p_orig.effective_until AS orig_until,
            c_orig.version AS orig_version,
            c_orig.reason AS orig_reason,
            c_orig.created_at AS orig_created_at,
            p_ov.id AS ov_id,
            p_ov.baseline_revision AS ov_baseline,
            p_ov.schedule AS ov_schedule,
            p_ov.effective_from AS ov_from,
            p_ov.effective_until AS ov_until,
            c_ov.version AS ov_version,
            c_ov.reason AS ov_reason,
            c_ov.created_at AS ov_created_at,
            r_ov.promotion_id AS ov_retired_id,
            r_ov.effective_until AS ov_retired_until,
            c_ov_ret.reason AS ov_retired_reason,
            p_pref.id AS pref_id,
            p_pref.effective_from AS pref_from,
            p_pref.effective_until AS pref_until,
            p_tail.id AS tail_id,
            p_tail.effective_from AS tail_from,
            p_tail.effective_until AS tail_until
        FROM platform_retail_promotions p_orig
        JOIN platform_retail_price_changes c_orig ON c_orig.id = p_orig.id
        JOIN platform_retail_promotion_retirements r_ret ON r_ret.promotion_id = p_orig.id
        JOIN platform_retail_price_changes c_ret ON c_ret.id = r_ret.id
        JOIN platform_retail_promotions p_ov
          ON p_ov.head_id = p_orig.head_id
         AND p_ov.customer_organization_id = p_orig.customer_organization_id
        JOIN platform_retail_price_changes c_ov
          ON c_ov.id = p_ov.id
         AND c_ov.created_at = c_ret.created_at
         AND c_ov.actor_kind = c_ret.actor_kind
         AND c_ov.actor_operator_id IS NOT DISTINCT FROM c_ret.actor_operator_id
         AND c_ov.version > c_ret.version
        LEFT JOIN platform_retail_promotion_retirements r_ov
          ON r_ov.promotion_id = p_ov.id
        LEFT JOIN platform_retail_price_changes c_ov_ret
          ON c_ov_ret.id = r_ov.id
        LEFT JOIN LATERAL (
            SELECT p.id, p.effective_from, p.effective_until
            FROM platform_retail_promotions p
            JOIN platform_retail_price_changes c ON c.id = p.id
            LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
            WHERE p.head_id = p_orig.head_id
              AND p.customer_organization_id = p_orig.customer_organization_id
              AND r.promotion_id IS NULL
              AND c.created_at = c_ret.created_at
              AND c.actor_kind = c_ret.actor_kind
              AND c.actor_operator_id IS NOT DISTINCT FROM c_ret.actor_operator_id
              AND c.version > c_ret.version
              AND c.version < c_ov.version
              AND p.baseline_revision = p_orig.baseline_revision
              AND p.schedule = p_orig.schedule
              AND c.reason = c_orig.reason
              AND p.effective_from = r_ret.effective_until
              AND p.effective_until = p_ov.effective_from
            ORDER BY c.version ASC
            LIMIT 1
        ) p_pref ON TRUE
        LEFT JOIN LATERAL (
            SELECT p.id, p.effective_from, p.effective_until
            FROM platform_retail_promotions p
            JOIN platform_retail_price_changes c ON c.id = p.id
            LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
            WHERE p.head_id = p_orig.head_id
              AND p.customer_organization_id = p_orig.customer_organization_id
              AND r.promotion_id IS NULL
              AND c.created_at = c_ret.created_at
              AND c.actor_kind = c_ret.actor_kind
              AND c.actor_operator_id IS NOT DISTINCT FROM c_ret.actor_operator_id
              AND c.version > c_ret.version
              AND c.version < c_ov.version
              AND p.baseline_revision = p_orig.baseline_revision
              AND p.schedule = p_orig.schedule
              AND c.reason = c_orig.reason
              AND p.effective_from = p_ov.effective_until
              AND p.effective_until = p_orig.effective_until
            ORDER BY c.version ASC
            LIMIT 1
        ) p_tail ON TRUE
        WHERE p_orig.customer_organization_id IS NOT NULL
          AND p_orig.effective_until > now_epoch
          AND (
              c_ret.reason = 'Replaced: ' || c_ov.reason
              OR (length('Replaced: ' || c_ov.reason) > 500 AND c_ret.reason = c_ov.reason)
          )
          AND r_ret.effective_until < p_orig.effective_until
          AND p_ov.effective_from >= r_ret.effective_until
          AND p_ov.effective_until <= p_orig.effective_until
          -- Require exact proven fragment coverage for every non-empty remainder side!
          AND (r_ret.effective_until = p_ov.effective_from OR p_pref.id IS NOT NULL)
          AND (p_ov.effective_until = p_orig.effective_until OR p_tail.id IS NOT NULL)
          AND (p_pref.id IS NOT NULL OR p_tail.id IS NOT NULL)
        ORDER BY c_orig.version ASC, p_orig.id ASC
    LOOP
        -- Skip if already handled by an earlier provenance link
        IF EXISTS (SELECT 1 FROM _bd1_consumed_legacy_promos WHERE promotion_id = rec.orig_id) THEN
            CONTINUE;
        END IF;

        -- Only reconstruct when the override is either still active (`r_ov IS NULL`) OR
        -- was explicitly cancelled before its start (not superseded by another replacement).
        IF rec.ov_retired_id IS NOT NULL
           AND (
               rec.ov_retired_until > rec.ov_from
               OR COALESCE(rec.ov_retired_reason, '') LIKE 'Replaced: %'
           ) THEN
            CONTINUE;
        END IF;

        -- Record the reconstructed single underlying commercial agreement (`orig_id`).
        INSERT INTO platform_customer_pricing_agreements (
            id, head_id, customer_organization_id, baseline_revision, schedule,
            effective_from, effective_until, priority, reason, status, created_at, updated_at
        )
        VALUES (
            rec.orig_id, rec.head_id, rec.customer_organization_id, rec.orig_baseline,
            rec.orig_schedule, rec.orig_from, rec.orig_until, rec.orig_version,
            rec.orig_reason, 'active', rec.orig_created_at, rec.orig_created_at
        )
        ON CONFLICT (id) DO NOTHING;

        -- Record the temporary override as active or cancelled depending on explicit cancellation evidence.
        INSERT INTO platform_customer_pricing_agreements (
            id, head_id, customer_organization_id, baseline_revision, schedule,
            effective_from, effective_until, priority, reason, status, cancelled_at_epoch,
            created_at, updated_at
        )
        VALUES (
            rec.ov_id, rec.head_id, rec.customer_organization_id, rec.ov_baseline,
            rec.ov_schedule, rec.ov_from, rec.ov_until, rec.ov_version,
            rec.ov_reason,
            CASE WHEN rec.ov_retired_id IS NULL THEN 'active' ELSE 'cancelled' END,
            CASE WHEN rec.ov_retired_id IS NULL THEN NULL ELSE now_epoch END,
            rec.ov_created_at, rec.ov_created_at
        )
        ON CONFLICT (id) DO NOTHING;

        INSERT INTO _bd1_consumed_legacy_promos(promotion_id) VALUES (rec.orig_id) ON CONFLICT DO NOTHING;
        INSERT INTO _bd1_consumed_legacy_promos(promotion_id) VALUES (rec.ov_id) ON CONFLICT DO NOTHING;
        IF rec.pref_id IS NOT NULL THEN
            INSERT INTO _bd1_consumed_legacy_promos(promotion_id) VALUES (rec.pref_id) ON CONFLICT DO NOTHING;
        END IF;
        IF rec.tail_id IS NOT NULL THEN
            INSERT INTO _bd1_consumed_legacy_promos(promotion_id) VALUES (rec.tail_id) ON CONFLICT DO NOTHING;
        END IF;

        -- If the temporary override was already explicitly cancelled before upgrade (leaving a
        -- gap between prefix and tail in `platform_retail_promotions`), repair the future
        -- billing timeline atomically while preserving all historical rows before `now_epoch`.
        IF rec.ov_retired_id IS NOT NULL THEN
            restore_from := GREATEST(
                COALESCE(rec.pref_from, rec.orig_from),
                now_epoch
            );
            IF restore_from < rec.orig_until THEN
                SELECT version INTO STRICT cur_version
                FROM platform_retail_price_heads
                WHERE id = rec.head_id
                FOR NO KEY UPDATE;

                SELECT EXISTS(
                    SELECT 1
                    FROM platform_retail_promotions other
                    LEFT JOIN platform_retail_promotion_retirements ro ON ro.promotion_id = other.id
                    WHERE other.head_id = rec.head_id
                      AND other.customer_organization_id = rec.customer_organization_id
                      AND other.id IS DISTINCT FROM rec.pref_id
                      AND other.id IS DISTINCT FROM rec.tail_id
                      AND other.effective_from < LEAST(other.effective_until, COALESCE(ro.effective_until, other.effective_until))
                      AND restore_from < LEAST(other.effective_until, COALESCE(ro.effective_until, other.effective_until))
                      AND other.effective_from < rec.orig_until
                ) INTO has_other_overlap;

                IF NOT has_other_overlap THEN
                    IF rec.pref_id IS NOT NULL AND rec.pref_until > restore_from THEN
                        cutoff := LEAST(rec.pref_until, GREATEST(rec.pref_from, restore_from));
                        cur_version := cur_version + 1;
                        rev_id := gen_random_uuid();
                        idem_key := gen_random_uuid();
                        INSERT INTO platform_retail_price_changes(
                            id, head_id, version, action, idempotency_key, intent, reason, actor_kind, actor_operator_id
                        ) VALUES (
                            rev_id, rec.head_id, cur_version, 'promotion_retired', idem_key,
                            jsonb_build_object(
                                'action', 'promotion_retired',
                                'price_id', rec.head_id,
                                'promotion_id', rec.pref_id,
                                'input', jsonb_build_object(
                                    'effective_until', cutoff::text,
                                    'expected_version', (cur_version - 1)::text,
                                    'idempotency_key', idem_key,
                                    'reason', 'Rejoin underlying customer agreement after cancelled override'
                                )
                            ),
                            'Rejoin underlying customer agreement after cancelled override',
                            'installation', NULL
                        );
                        INSERT INTO platform_retail_promotion_retirements(id, head_id, promotion_id, effective_until)
                        VALUES (rev_id, rec.head_id, rec.pref_id, cutoff);
                        UPDATE platform_retail_price_heads SET version = cur_version WHERE id = rec.head_id;
                    END IF;

                    IF rec.tail_id IS NOT NULL AND rec.tail_until > restore_from THEN
                        cutoff := LEAST(rec.tail_until, GREATEST(rec.tail_from, restore_from));
                        cur_version := cur_version + 1;
                        rev_id := gen_random_uuid();
                        idem_key := gen_random_uuid();
                        INSERT INTO platform_retail_price_changes(
                            id, head_id, version, action, idempotency_key, intent, reason, actor_kind, actor_operator_id
                        ) VALUES (
                            rev_id, rec.head_id, cur_version, 'promotion_retired', idem_key,
                            jsonb_build_object(
                                'action', 'promotion_retired',
                                'price_id', rec.head_id,
                                'promotion_id', rec.tail_id,
                                'input', jsonb_build_object(
                                    'effective_until', cutoff::text,
                                    'expected_version', (cur_version - 1)::text,
                                    'idempotency_key', idem_key,
                                    'reason', 'Rejoin underlying customer agreement after cancelled override'
                                )
                            ),
                            'Rejoin underlying customer agreement after cancelled override',
                            'installation', NULL
                        );
                        INSERT INTO platform_retail_promotion_retirements(id, head_id, promotion_id, effective_until)
                        VALUES (rev_id, rec.head_id, rec.tail_id, cutoff);
                        UPDATE platform_retail_price_heads SET version = cur_version WHERE id = rec.head_id;
                    END IF;

                    cur_version := cur_version + 1;
                    rev_id := gen_random_uuid();
                    idem_key := gen_random_uuid();
                    INSERT INTO platform_retail_price_changes(
                        id, head_id, version, action, idempotency_key, intent, reason, actor_kind, actor_operator_id
                    ) VALUES (
                        rev_id, rec.head_id, cur_version, 'promotion_published', idem_key,
                        jsonb_build_object(
                            'action', 'promotion_published',
                            'price_id', rec.head_id,
                            'input', jsonb_build_object(
                                'baseline_revision', rec.orig_baseline,
                                'customer_organization_id', rec.customer_organization_id,
                                'schedule', rec.orig_schedule,
                                'effective_from', restore_from::text,
                                'effective_until', rec.orig_until::text,
                                'expected_version', (cur_version - 1)::text,
                                'idempotency_key', idem_key,
                                'reason', rec.orig_reason
                            )
                        ),
                        rec.orig_reason,
                        'installation', NULL
                    );
                    INSERT INTO platform_retail_promotions(
                        id, head_id, baseline_revision, customer_organization_id,
                        effective_from, effective_until, schedule
                    ) VALUES (
                        rev_id, rec.head_id, rec.orig_baseline, rec.customer_organization_id,
                        restore_from, rec.orig_until, rec.orig_schedule
                    );
                    UPDATE platform_retail_price_heads SET version = cur_version WHERE id = rec.head_id;
                    INSERT INTO _bd1_consumed_legacy_promos(promotion_id) VALUES (rev_id) ON CONFLICT DO NOTHING;
                END IF;
            END IF;
        END IF;
    END LOOP;

    -- Backfill all remaining unretired active/future customer promotions that were NOT part of
    -- a proven split reconstruction (never merging unrelated promotions).
    INSERT INTO platform_customer_pricing_agreements (
        id,
        head_id,
        customer_organization_id,
        baseline_revision,
        schedule,
        effective_from,
        effective_until,
        priority,
        reason,
        status,
        created_at,
        updated_at
    )
    SELECT
        p.id,
        p.head_id,
        p.customer_organization_id,
        p.baseline_revision,
        p.schedule,
        p.effective_from,
        LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)),
        pc.version,
        pc.reason,
        'active',
        pc.created_at,
        pc.created_at
    FROM platform_retail_promotions p
    JOIN platform_retail_price_changes pc ON pc.id = p.id
    LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
    WHERE p.customer_organization_id IS NOT NULL
      AND p.effective_from < LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until))
      AND LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)) > now_epoch
      AND NOT EXISTS (
          SELECT 1 FROM _bd1_consumed_legacy_promos c WHERE c.promotion_id = p.id
      )
    ON CONFLICT (id) DO NOTHING;
END;
$$;
