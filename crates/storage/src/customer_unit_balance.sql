WITH lots AS MATERIALIZED (
    SELECT * FROM customer_unit_lots WHERE organization_id=$1
), held AS (
    SELECT r.lot_id,sum(r.end_atom-r.first_atom) AS atoms
    FROM customer_unit_reserved_ranges r JOIN lots l ON l.id=r.lot_id
    WHERE NOT EXISTS (SELECT 1 FROM customer_unit_resolutions c WHERE c.attempt_id=r.attempt_id)
    GROUP BY r.lot_id
), charged AS (
    SELECT c.lot_id,sum(c.end_atom-c.first_atom) AS atoms
    FROM customer_unit_consumed_ranges c JOIN lots l ON l.id=c.lot_id GROUP BY c.lot_id
), restored AS (
    SELECT c.lot_id,sum(LEAST(r.end_atom,c.charge_offset+c.end_atom-c.first_atom)
        - GREATEST(r.first_atom,c.charge_offset)) AS atoms
    FROM customer_unit_consumed_ranges c JOIN lots l ON l.id=c.lot_id
    JOIN customer_unit_restorations r ON r.attempt_id=c.attempt_id
        AND r.first_atom<c.charge_offset+(c.end_atom-c.first_atom)
        AND r.end_atom>c.charge_offset
    GROUP BY c.lot_id
), reversal_status AS (
    SELECT r.id,
        r.lot_id,
        r.provenance,
        r.refund_backing_nanos,
        COALESCE(
            ev.status,
            CASE
                WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'simulated_credits_withdrawn'
                ELSE 'awaiting_external_refund'
            END
        ) AS latest_status,
        EXISTS (
            SELECT 1 FROM customer_unit_purchase_reversal_releases rel
            WHERE rel.reversal_id = r.id
        ) AS unfrozen
    FROM customer_unit_purchase_reversals r
    JOIN lots l ON l.id = r.lot_id
    LEFT JOIN LATERAL (
        SELECT e.status
        FROM customer_unit_purchase_refund_events e
        WHERE e.reversal_id = r.id
        ORDER BY e.sequence DESC
        LIMIT 1
    ) ev ON TRUE
), reversal_buckets AS (
    -- Split occupied purchase-reversal ranges strictly per Section 12 Rule 5:
    -- 1. settled_reversed_atoms: verified confirmed external cash refunds only.
    -- 2. pending_refund_frozen_atoms: cash-backed refund requests frozen while
    --    awaiting external verification/confirmation or after failure before unfreeze.
    --    Reduces available_atoms, NEVER counted as settled reversed_atoms or refunded cash.
    -- 3. simulated_withdrawn_atoms: independent simulated/zero-backing withdrawals.
    -- 4. unfrozen_failed_refund_atoms: preserved release evidence (no longer reduces available).
    SELECT p.lot_id,
        COALESCE(sum(p.end_atom - p.first_atom) FILTER (
            WHERE NOT rs.unfrozen
              AND rs.provenance = 'purchased'
              AND rs.refund_backing_nanos > 0
              AND rs.latest_status = 'confirmed_external_refund'
        ), 0) AS settled_reversed_atoms,
        COALESCE(sum(p.end_atom - p.first_atom) FILTER (
            WHERE NOT rs.unfrozen
              AND rs.provenance = 'purchased'
              AND rs.refund_backing_nanos > 0
              AND rs.latest_status IN (
                  'awaiting_external_refund',
                  'receipt_submitted_pending_verification',
                  'external_refund_failed'
              )
        ), 0) AS pending_refund_frozen_atoms,
        COALESCE(sum(p.end_atom - p.first_atom) FILTER (
            WHERE NOT rs.unfrozen
              AND (rs.provenance = 'simulated' OR rs.refund_backing_nanos <= 0)
        ), 0) AS simulated_withdrawn_atoms,
        COALESCE(sum(p.end_atom - p.first_atom) FILTER (
            WHERE rs.unfrozen
        ), 0) AS unfrozen_failed_refund_atoms
    FROM customer_unit_purchase_reversal_ranges p
    JOIN reversal_status rs ON rs.id = p.reversal_id
    GROUP BY p.lot_id
), amounts AS (
    SELECT l.*,COALESCE(h.atoms,0) AS held_atoms,COALESCE(c.atoms,0) AS charged_atoms,
        COALESCE(r.atoms,0) AS restored_atoms,
        COALESCE(rb.settled_reversed_atoms,0) AS reversed_atoms,
        COALESCE(rb.pending_refund_frozen_atoms,0) AS pending_refund_frozen_atoms,
        COALESCE(rb.simulated_withdrawn_atoms,0) AS simulated_withdrawn_atoms,
        COALESCE(rb.unfrozen_failed_refund_atoms,0) AS unfrozen_failed_refund_atoms,
        l.credit_atoms - COALESCE(rb.settled_reversed_atoms,0) - COALESCE(rb.simulated_withdrawn_atoms,0) AS net_issued_atoms,
        l.credit_atoms
            - COALESCE(rb.settled_reversed_atoms,0)
            - COALESCE(rb.pending_refund_frozen_atoms,0)
            - COALESCE(rb.simulated_withdrawn_atoms,0)
            - COALESCE(h.atoms,0)
            - COALESCE(c.atoms,0)
            + COALESCE(r.atoms,0) AS remaining
    FROM lots l LEFT JOIN held h ON h.lot_id=l.id
    LEFT JOIN charged c ON c.lot_id=l.id LEFT JOIN restored r ON r.lot_id=l.id
    LEFT JOIN reversal_buckets rb ON rb.lot_id=l.id
), groups AS (
    SELECT a.definition_revision,a.provenance,
        sum(a.credit_atoms)::text AS gross_issued_atoms,
        sum(a.reversed_atoms)::text AS reversed_atoms,
        sum(a.pending_refund_frozen_atoms)::text AS pending_refund_frozen_atoms,
        sum(a.simulated_withdrawn_atoms)::text AS simulated_withdrawn_atoms,
        sum(a.unfrozen_failed_refund_atoms)::text AS unfrozen_failed_refund_atoms,
        sum(a.net_issued_atoms)::text AS issued_atoms,sum(a.held_atoms)::text AS held_atoms,
        sum(a.charged_atoms)::text AS charged_atoms,sum(a.restored_atoms)::text AS restored_atoms,
        sum(CASE WHEN a.expires_at<=statement_timestamp() THEN a.remaining ELSE 0 END)::text AS expired_atoms,
        sum(CASE WHEN a.expires_at<=statement_timestamp() THEN 0 ELSE a.remaining END)::text AS available_atoms
    FROM amounts a GROUP BY a.definition_revision,a.provenance
)
SELECT EXISTS(SELECT 1 FROM organizations WHERE id=$1),jsonb_build_object(
    'billing_mode',c.billing_mode,'atoms_per_unit','1000000000',
    'definition',(
        SELECT jsonb_build_object(
            'revision',d.revision::text,'name',d.name,'display_precision',d.display_precision,
            'atoms_per_unit','1000000000'
        ) FROM customer_unit_definitions d ORDER BY d.revision DESC LIMIT 1
    ),
    'purchase_rules',COALESCE((
        SELECT jsonb_agg(item ORDER BY payment_currency)
        FROM (
            SELECT DISTINCT ON (r.payment_currency)
                r.payment_currency,
                jsonb_build_object(
                    'revision',r.revision::text,
                    'definition_revision',r.definition_revision::text,
                    'payment_currency',r.payment_currency,
                    'numerator',r.numerator::text,
                    'denominator',r.denominator::text
                ) AS item
            FROM customer_unit_purchase_rules r
            WHERE r.definition_revision = (SELECT max(revision) FROM customer_unit_definitions)
            ORDER BY r.payment_currency, r.revision DESC
        ) rules
    ),'[]'::jsonb),
    'balances',COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'definition_revision',g.definition_revision::text,'name',d.name,'display_precision',d.display_precision,
        'provenance',g.provenance,'gross_issued_atoms',g.gross_issued_atoms,'reversed_atoms',g.reversed_atoms,
        'pending_refund_frozen_atoms',g.pending_refund_frozen_atoms,
        'simulated_withdrawn_atoms',g.simulated_withdrawn_atoms,
        'unfrozen_failed_refund_atoms',g.unfrozen_failed_refund_atoms,
        'issued_atoms',g.issued_atoms,'held_atoms',g.held_atoms,
        'charged_atoms',g.charged_atoms,'restored_atoms',g.restored_atoms,
        'expired_atoms',g.expired_atoms,'available_atoms',g.available_atoms
    ) ORDER BY g.definition_revision,g.provenance) FROM groups g
        JOIN customer_unit_definitions d ON d.revision=g.definition_revision),'[]'::jsonb),
    'purchases',COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'order_id',a.order_id::text,'created_at',to_char(a.created_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
        'definition_revision',a.definition_revision::text,'name',d.name,'display_precision',d.display_precision,
        'provenance',a.provenance,'cash_backed',(a.provenance = 'purchased' AND a.backing_nanos > 0),'payment_currency',a.payment_currency,
        'payment_nanos',a.payment_nanos::text,'backing_nanos',a.backing_nanos::text,
        'payment_notification_verified',EXISTS(SELECT 1 FROM payment_notification_proofs pnp WHERE pnp.order_id = a.order_id),
        'issued_atoms',a.credit_atoms::text,
        'reversed_atoms',a.reversed_atoms::text,
        'pending_refund_frozen_atoms',a.pending_refund_frozen_atoms::text,
        'simulated_withdrawn_atoms',a.simulated_withdrawn_atoms::text,
        'unfrozen_failed_refund_atoms',a.unfrozen_failed_refund_atoms::text,
        'available_atoms',a.remaining::text,
        'reversals',COALESCE((
            SELECT jsonb_agg(jsonb_build_object(
                'id',r.id::text,
                'created_at',to_char(r.created_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
                'credit_atoms',r.credit_atoms::text,
                'refund_payment_nanos',r.refund_payment_nanos::text,
                'refund_backing_nanos',r.refund_backing_nanos::text,
                'cash_backed',(r.provenance = 'purchased' AND r.refund_backing_nanos > 0),
                'reason',r.reason,
                'external_refund_status',COALESCE(ev.status, CASE WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'simulated_credits_withdrawn' ELSE 'awaiting_external_refund' END),
                'external_refund_executed',COALESCE(ev.status = 'confirmed_external_refund', FALSE),
                'external_refund_terminal',COALESCE(ev.status IN ('simulated_credits_withdrawn', 'confirmed_external_refund', 'external_refund_failed_unfrozen'), r.provenance = 'simulated' OR r.refund_backing_nanos <= 0),
                'external_refund_unfrozen',EXISTS(SELECT 1 FROM customer_unit_purchase_reversal_releases rel WHERE rel.reversal_id = r.id),
                'external_refund_revision',COALESCE(ev.sequence, 1)::text,
                'external_refund_channel',ev.external_channel,
                'external_refund_reference',ev.external_reference,
                'external_refund_note',ev.note,
                'external_refund_failure_reason',pr.failure_reason,
                'external_refund_updated_at',to_char(COALESCE(ev.created_at, r.created_at) AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
            ) ORDER BY r.created_at DESC, r.id DESC)
            FROM customer_unit_purchase_reversals r
            LEFT JOIN LATERAL (
                SELECT e.status, e.sequence, e.external_channel, e.external_reference, e.note, e.verification_proof_id, e.created_at
                FROM customer_unit_purchase_refund_events e
                WHERE e.reversal_id = r.id
                ORDER BY e.sequence DESC
                LIMIT 1
            ) ev ON TRUE
            LEFT JOIN payment_refund_verification_proofs pr ON pr.id = ev.verification_proof_id
            WHERE r.organization_id = a.organization_id AND r.order_id = a.order_id
        ),'[]'::jsonb)
    ) ORDER BY a.created_at DESC, a.id DESC) FROM amounts a
        JOIN customer_unit_definitions d ON d.revision=a.definition_revision
        WHERE a.order_id IS NOT NULL),'[]'::jsonb),
    'recent_charges',COALESCE((SELECT jsonb_agg(item) FROM (
        SELECT jsonb_build_object(
            'attempt_id',uc.attempt_id::text,
            'reference',a.public_reference,
            'charged_at',to_char(uc.charged_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
            'model_alias',o.model_alias,
            'definition_revision',uc.definition_revision::text,
            'name',uc.unit_name,
            'display_precision',uc.display_precision,
            'charged_atoms',uc.charged_atoms::text,
            'restored_atoms',uc.restored_atoms::text,
            'refundable_atoms',uc.net_atoms::text
        ) AS item
        FROM customer_activity_unit_charges uc
        JOIN attempts a ON a.id = uc.attempt_id AND a.organization_id = uc.organization_id AND a.project_id = uc.project_id
        JOIN operations o ON o.id = a.operation_id AND o.organization_id = a.organization_id AND o.project_id = a.project_id
        WHERE uc.organization_id = $1 AND uc.charged_atoms > 0
        ORDER BY uc.charged_at DESC, uc.attempt_id DESC
        LIMIT 50
    ) rc),'[]'::jsonb)
) FROM customer_unit_configuration c WHERE singleton;
