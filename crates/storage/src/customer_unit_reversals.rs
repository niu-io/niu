//! Exact Credits purchase reversals and original-range backing conservation.
//! Reversals remove only unoccupied ranges of the original purchase lot and
//! require processor minor-unit precision without discarding residual atoms.
//! Recording a reversal never executes an external payment-processor transfer.
use crate::{OperatorAuditActor, Store, StoreError};
use niu_metered_cost::credit_range_backing;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

const PROCESSOR_MINOR_UNIT_NANOS: i64 = 10_000_000;

#[derive(sqlx::FromRow)]
struct PurchaseLotRow {
    id: Uuid,
    order_id: Uuid,
    definition_revision: i64,
    name: String,
    display_precision: i16,
    credit_atoms: i64,
    provenance: String,
    payment_currency: String,
    payment_nanos: i64,
    backing_nanos: i64,
    held_atoms: i64,
    charged_atoms: i64,
    restored_atoms: i64,
    reversed_atoms: i64,
}

struct ReversiblePrefix {
    available_atoms: i64,
    available_payment_nanos: i64,
    available_backing_nanos: i64,
    requested_atoms: i64,
    reversible_atoms: i64,
    refund_payment_nanos: i64,
    refund_backing_nanos: i64,
    residual_credit_atoms: i64,
    residual_payment_nanos: i64,
    residual_backing_nanos: i64,
    ranges: Vec<(i64, i64, i64, i64)>,
}

fn compute_reversible_prefix(
    lot: &PurchaseLotRow,
    unoccupied: &[(i64, i64)],
    requested_atoms_opt: Option<i64>,
) -> Result<ReversiblePrefix, StoreError> {
    let mut available_atoms = 0i64;
    let mut available_payment_nanos = 0i64;
    let mut available_backing_nanos = 0i64;
    for &(first, end) in unoccupied {
        let span = end
            .checked_sub(first)
            .filter(|&v| v > 0)
            .ok_or(StoreError::InvalidCustomerUnit)?;
        let payment = credit_range_backing(lot.credit_atoms, lot.payment_nanos, first, end)
            .map_err(|_| StoreError::InvalidCustomerUnit)?;
        let backing = credit_range_backing(lot.credit_atoms, lot.backing_nanos, first, end)
            .map_err(|_| StoreError::InvalidCustomerUnit)?;
        available_atoms = available_atoms
            .checked_add(span)
            .ok_or(StoreError::InvalidCustomerUnit)?;
        available_payment_nanos = available_payment_nanos
            .checked_add(payment)
            .ok_or(StoreError::InvalidCustomerUnit)?;
        available_backing_nanos = available_backing_nanos
            .checked_add(backing)
            .ok_or(StoreError::InvalidCustomerUnit)?;
    }

    let requested_atoms = match requested_atoms_opt {
        Some(value) => {
            if value <= 0 {
                return Err(StoreError::InvalidCustomerUnit);
            }
            if value > available_atoms {
                return Err(StoreError::Conflict);
            }
            value
        }
        None => available_atoms,
    };

    let mut selected = Vec::new();
    let mut remaining = requested_atoms;
    let mut selected_payment_nanos = 0i64;
    let mut selected_backing_nanos = 0i64;
    for &(first, end) in unoccupied {
        if remaining == 0 {
            break;
        }
        let take = remaining.min(end - first);
        let sub_end = first + take;
        let payment = credit_range_backing(lot.credit_atoms, lot.payment_nanos, first, sub_end)
            .map_err(|_| StoreError::InvalidCustomerUnit)?;
        let backing = credit_range_backing(lot.credit_atoms, lot.backing_nanos, first, sub_end)
            .map_err(|_| StoreError::InvalidCustomerUnit)?;
        selected.push((first, sub_end, payment, backing));
        selected_payment_nanos = selected_payment_nanos
            .checked_add(payment)
            .ok_or(StoreError::InvalidCustomerUnit)?;
        selected_backing_nanos = selected_backing_nanos
            .checked_add(backing)
            .ok_or(StoreError::InvalidCustomerUnit)?;
        remaining -= take;
    }

    let target_payment_nanos =
        (selected_payment_nanos / PROCESSOR_MINOR_UNIT_NANOS) * PROCESSOR_MINOR_UNIT_NANOS;
    let mut ranges = Vec::new();
    let mut accum_payment = 0i64;
    let mut accum_backing = 0i64;
    let mut reversible_atoms = 0i64;

    if target_payment_nanos > 0 {
        for (first, end, payment, backing) in selected {
            if accum_payment + payment < target_payment_nanos {
                ranges.push((first, end, payment, backing));
                accum_payment += payment;
                accum_backing += backing;
                reversible_atoms += end - first;
            } else {
                let needed_payment = target_payment_nanos - accum_payment;
                let start_floor = (i128::from(lot.payment_nanos) * i128::from(first))
                    / i128::from(lot.credit_atoms);
                let target_floor = start_floor + i128::from(needed_payment);
                let cut_end_i128 = (target_floor * i128::from(lot.credit_atoms)
                    + i128::from(lot.payment_nanos)
                    - 1)
                    / i128::from(lot.payment_nanos);
                let cut_end = i64::try_from(cut_end_i128)
                    .map_err(|_| StoreError::InvalidCustomerUnit)?
                    .clamp(first + 1, end);
                let cut_payment =
                    credit_range_backing(lot.credit_atoms, lot.payment_nanos, first, cut_end)
                        .map_err(|_| StoreError::InvalidCustomerUnit)?;
                let cut_backing =
                    credit_range_backing(lot.credit_atoms, lot.backing_nanos, first, cut_end)
                        .map_err(|_| StoreError::InvalidCustomerUnit)?;
                if accum_payment + cut_payment != target_payment_nanos {
                    ranges.clear();
                    accum_payment = 0;
                    accum_backing = 0;
                    reversible_atoms = 0;
                    break;
                }
                ranges.push((first, cut_end, cut_payment, cut_backing));
                accum_payment += cut_payment;
                accum_backing += cut_backing;
                reversible_atoms += cut_end - first;
                break;
            }
        }
    }

    Ok(ReversiblePrefix {
        available_atoms,
        available_payment_nanos,
        available_backing_nanos,
        requested_atoms,
        reversible_atoms,
        refund_payment_nanos: accum_payment,
        refund_backing_nanos: accum_backing,
        residual_credit_atoms: requested_atoms - reversible_atoms,
        residual_payment_nanos: selected_payment_nanos - accum_payment,
        residual_backing_nanos: selected_backing_nanos - accum_backing,
        ranges,
    })
}

async fn load_purchase_lot(
    tx: &mut Transaction<'_, Postgres>,
    organization: Uuid,
    order: Uuid,
) -> Result<Option<(PurchaseLotRow, Vec<(i64, i64)>)>, StoreError> {
    let lot: Option<PurchaseLotRow> = sqlx::query_as(
        "SELECT l.id,
                l.order_id,
                l.definition_revision,
                d.name,
                d.display_precision,
                l.credit_atoms,
                l.provenance,
                l.payment_currency,
                l.payment_nanos,
                l.backing_nanos,
                COALESCE((
                    SELECT SUM(r.end_atom - r.first_atom)::bigint
                    FROM customer_unit_reserved_ranges r
                    WHERE r.lot_id = l.id
                      AND NOT EXISTS (
                          SELECT 1 FROM customer_unit_resolutions s
                          WHERE s.attempt_id = r.attempt_id
                      )
                ), 0) AS held_atoms,
                COALESCE((
                    SELECT SUM(c.end_atom - c.first_atom)::bigint
                    FROM customer_unit_consumed_ranges c
                    WHERE c.lot_id = l.id
                ), 0) AS charged_atoms,
                COALESCE((
                    SELECT SUM(
                        LEAST(r.end_atom, c.charge_offset + c.end_atom - c.first_atom)
                        - GREATEST(r.first_atom, c.charge_offset)
                    )::bigint
                    FROM customer_unit_consumed_ranges c
                    JOIN customer_unit_restorations r
                      ON r.attempt_id = c.attempt_id
                     AND r.first_atom < c.charge_offset + (c.end_atom - c.first_atom)
                     AND r.end_atom > c.charge_offset
                    WHERE c.lot_id = l.id
                ), 0) AS restored_atoms,
                COALESCE((
                    SELECT SUM(p.end_atom - p.first_atom)::bigint
                    FROM customer_unit_purchase_reversal_ranges p
                    WHERE p.lot_id = l.id
                      AND NOT EXISTS (
                          SELECT 1 FROM customer_unit_purchase_reversal_releases rel
                          WHERE rel.reversal_id = p.reversal_id
                      )
                ), 0) AS reversed_atoms
         FROM customer_unit_lots l
         JOIN customer_unit_definitions d ON d.revision = l.definition_revision
         WHERE l.organization_id = $1 AND l.order_id = $2",
    )
    .bind(organization)
    .bind(order)
    .fetch_optional(&mut **tx)
    .await?;

    let Some(lot) = lot else {
        return Ok(None);
    };

    let unoccupied: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT lower(f.atoms), upper(f.atoms)
         FROM unnest(
             int8multirange(int8range(0, $1, '[)'))
             - COALESCE((
                 SELECT range_agg(o.atoms)
                 FROM customer_unit_occupied_ranges o
                 WHERE o.lot_id = $2
             ), '{}'::int8multirange)
         ) AS f(atoms)
         ORDER BY lower(f.atoms)",
    )
    .bind(lot.credit_atoms)
    .bind(lot.id)
    .fetch_all(&mut **tx)
    .await?;

    Ok(Some((lot, unoccupied)))
}

async fn load_reversal_receipt(
    tx: &mut Transaction<'_, Postgres>,
    order: Uuid,
    reversal_id: Uuid,
) -> Result<Value, StoreError> {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'id', r.id,
            'order_id', r.order_id,
            'lot_id', r.lot_id,
            'definition_revision', r.definition_revision::text,
            'name', d.name,
            'display_precision', d.display_precision,
            'atoms_per_unit', '1000000000',
            'provenance', r.provenance,
            'cash_backed', (r.provenance = 'purchased' AND r.refund_backing_nanos > 0),
            'payment_currency', r.payment_currency,
            'processor_minor_unit_nanos', '10000000',
            'credit_atoms', r.credit_atoms::text,
            'refund_payment_nanos', r.refund_payment_nanos::text,
            'refund_backing_nanos', r.refund_backing_nanos::text,
            'reason', r.reason,
            'created_at', to_char(r.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
            'external_refund_status', COALESCE(ev.status, CASE WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'simulated_credits_withdrawn' ELSE 'awaiting_external_refund' END),
            'external_refund_executed', COALESCE(ev.status = 'confirmed_external_refund', FALSE),
            'external_refund_terminal', COALESCE(ev.status IN ('simulated_credits_withdrawn', 'confirmed_external_refund', 'external_refund_failed_unfrozen'), r.provenance = 'simulated' OR r.refund_backing_nanos <= 0),
            'external_refund_unfrozen', EXISTS(SELECT 1 FROM customer_unit_purchase_reversal_releases rel WHERE rel.reversal_id = r.id),
            'external_refund_revision', COALESCE(ev.sequence, 1)::text,
            'external_refund_channel', ev.external_channel,
            'external_refund_reference', ev.external_reference,
            'external_refund_note', ev.note,
            'external_refund_failure_reason', pr.failure_reason,
            'external_refund_proof_id', ev.verification_proof_id,
            'external_refund_updated_at', to_char(COALESCE(ev.created_at, r.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
            'ranges', COALESCE((
                SELECT jsonb_agg(jsonb_build_object(
                    'first_atom', g.first_atom::text,
                    'end_atom', g.end_atom::text,
                    'credit_atoms', (g.end_atom - g.first_atom)::text,
                    'payment_nanos', g.payment_nanos::text,
                    'backing_nanos', g.backing_nanos::text
                ) ORDER BY g.ordinal)
                FROM customer_unit_purchase_reversal_ranges g
                WHERE g.reversal_id = r.id
            ), '[]'::jsonb)
        )
        FROM customer_unit_purchase_reversals r
        JOIN customer_unit_definitions d ON d.revision = r.definition_revision
        LEFT JOIN LATERAL (
            SELECT e.status, e.sequence, e.external_channel, e.external_reference, e.note, e.verification_proof_id, e.created_at
            FROM customer_unit_purchase_refund_events e
            WHERE e.reversal_id = r.id
            ORDER BY e.sequence DESC
            LIMIT 1
        ) ev ON TRUE
        LEFT JOIN payment_refund_verification_proofs pr ON pr.id = ev.verification_proof_id
        WHERE r.order_id = $1 AND r.id = $2",
    )
    .bind(order)
    .bind(reversal_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(StoreError::from)
}

/// Manual operator submission of an external refund voucher reference.
/// Operators can only submit a voucher for pending verification; they can never
/// assert `confirmed_external_refund`.
pub struct CustomerUnitRefundReceiptInput<'a> {
    pub external_channel: Option<&'a str>,
    pub external_reference: &'a str,
    pub note: Option<&'a str>,
    pub expected_revision: i64,
    pub idempotency_key: Uuid,
}

/// System-only cryptographically verified external refund proof.
pub struct VerifiedExternalRefundProofInput<'a> {
    pub gateway: &'a str,
    pub merchant: &'a str,
    pub original_transaction_ref: &'a str,
    pub external_refund_id: &'a str,
    pub event_id: &'a str,
    pub event_type: &'a str,
    pub currency: &'a str,
    pub amount_nanos: i64,
    pub succeeded: bool,
    pub failure_reason: Option<&'a str>,
    pub signature_sha256: &'a [u8; 32],
    pub payload_sha256: &'a [u8; 32],
    pub livemode: bool,
    pub simulated: bool,
}

/// Explicit unfreeze input for a reversal whose external refund definitely failed.
pub struct UnfreezeFailedPurchaseRefundInput<'a> {
    pub reason: &'a str,
    pub expected_revision: i64,
    pub idempotency_key: Uuid,
}

#[allow(clippy::too_many_arguments)]
async fn ensure_baseline_refund_event(
    tx: &mut Transaction<'_, Postgres>,
    reversal_id: Uuid,
    organization: Uuid,
    order: Uuid,
    provenance: &str,
    backing_nanos: i64,
    reversal_idempotency_key: Uuid,
    actor_kind: &str,
    actor_operator_id: Option<Uuid>,
) -> Result<(i64, String, Option<Uuid>), StoreError> {
    let latest: Option<(i64, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT sequence, status, verification_proof_id
         FROM customer_unit_purchase_refund_events
         WHERE reversal_id = $1
         ORDER BY sequence DESC
         LIMIT 1",
    )
    .bind(reversal_id)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = latest {
        return Ok(row);
    }
    let baseline_status = if provenance == "simulated" || backing_nanos <= 0 {
        "simulated_credits_withdrawn"
    } else {
        "awaiting_external_refund"
    };
    let baseline_note = if provenance == "simulated" || backing_nanos <= 0 {
        "Simulated or zero-cash-backing credits withdrawn; no external cash transfer"
    } else {
        "Credits reversed locally; external payment channel refund not yet verified"
    };
    sqlx::query(
        "INSERT INTO customer_unit_purchase_refund_events (
            id, reversal_id, organization_id, order_id, sequence, status,
            note, idempotency_key, actor_kind, actor_operator_id
        ) VALUES ($1, $2, $3, $4, 1, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::new_v4())
    .bind(reversal_id)
    .bind(organization)
    .bind(order)
    .bind(baseline_status)
    .bind(baseline_note)
    .bind(reversal_idempotency_key)
    .bind(actor_kind)
    .bind(actor_operator_id)
    .execute(&mut **tx)
    .await?;
    Ok((1, baseline_status.to_owned(), None))
}

#[derive(Clone, Debug)]
pub struct ReversalVerificationTarget {
    pub reversal_id: Uuid,
    pub organization_id: Uuid,
    pub order_id: Uuid,
    pub merchant: String,
    pub provider_payment_intent: String,
    pub provider_charge_id: Option<String>,
    pub payment_currency: String,
    pub refund_payment_nanos: i64,
}

#[derive(Clone, Debug)]
pub struct RecordedRefundProof {
    pub proof_id: Uuid,
    pub reversal_id: Uuid,
    pub order_id: Uuid,
    pub gateway: String,
    pub merchant: String,
    pub original_transaction_ref: String,
    pub provider_charge_id: Option<String>,
    pub external_refund_id: String,
    pub event_id: String,
    pub event_type: String,
    pub currency: String,
    pub amount_nanos: i64,
    pub outcome: String,
    pub livemode: bool,
}

impl Store {
    /// Preview a purchase reversal on unoccupied ranges of an original purchase
    /// lot, reporting exact processor-precision refund amounts, residual atoms
    /// and backing, and prior committed reversal receipts.
    pub async fn preview_customer_unit_purchase_reversal(
        &self,
        organization: Uuid,
        order: Uuid,
        credit_atoms: Option<i64>,
    ) -> Result<Option<Value>, StoreError> {
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let Some((lot, unoccupied)) = load_purchase_lot(&mut tx, organization, order).await? else {
            return Ok(None);
        };
        let prefix = compute_reversible_prefix(&lot, &unoccupied, credit_atoms)?;
        let notification_proof_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*)::bigint FROM payment_notification_proofs WHERE order_id = $1",
        )
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        let reversals: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(jsonb_build_object(
                'id', r.id,
                'order_id', r.order_id,
                'lot_id', r.lot_id,
                'definition_revision', r.definition_revision::text,
                'name', d.name,
                'display_precision', d.display_precision,
                'atoms_per_unit', '1000000000',
                'provenance', r.provenance,
                'cash_backed', (r.provenance = 'purchased' AND r.refund_backing_nanos > 0),
                'payment_currency', r.payment_currency,
                'processor_minor_unit_nanos', '10000000',
                'credit_atoms', r.credit_atoms::text,
                'refund_payment_nanos', r.refund_payment_nanos::text,
                'refund_backing_nanos', r.refund_backing_nanos::text,
                'reason', r.reason,
                'created_at', to_char(r.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                'external_refund_status', COALESCE(ev.status, CASE WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'simulated_credits_withdrawn' ELSE 'awaiting_external_refund' END),
                'external_refund_executed', COALESCE(ev.status = 'confirmed_external_refund', FALSE),
                'external_refund_terminal', COALESCE(ev.status IN ('simulated_credits_withdrawn', 'confirmed_external_refund', 'external_refund_failed_unfrozen'), r.provenance = 'simulated' OR r.refund_backing_nanos <= 0),
                'external_refund_unfrozen', EXISTS(SELECT 1 FROM customer_unit_purchase_reversal_releases rel WHERE rel.reversal_id = r.id),
                'external_refund_revision', COALESCE(ev.sequence, 1)::text,
                'external_refund_channel', ev.external_channel,
                'external_refund_reference', ev.external_reference,
                'external_refund_note', ev.note,
                'external_refund_failure_reason', pr.failure_reason,
                'external_refund_proof_id', ev.verification_proof_id,
                'external_refund_updated_at', to_char(COALESCE(ev.created_at, r.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                'ranges', COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'first_atom', g.first_atom::text,
                        'end_atom', g.end_atom::text,
                        'credit_atoms', (g.end_atom - g.first_atom)::text,
                        'payment_nanos', g.payment_nanos::text,
                        'backing_nanos', g.backing_nanos::text
                    ) ORDER BY g.ordinal)
                    FROM customer_unit_purchase_reversal_ranges g
                    WHERE g.reversal_id = r.id
                ), '[]'::jsonb)
            ) ORDER BY r.created_at ASC, r.id ASC), '[]'::jsonb)
            FROM customer_unit_purchase_reversals r
            JOIN customer_unit_definitions d ON d.revision = r.definition_revision
            LEFT JOIN LATERAL (
                SELECT e.status, e.sequence, e.external_channel, e.external_reference, e.note, e.verification_proof_id, e.created_at
                FROM customer_unit_purchase_refund_events e
                WHERE e.reversal_id = r.id
                ORDER BY e.sequence DESC
                LIMIT 1
            ) ev ON TRUE
            LEFT JOIN payment_refund_verification_proofs pr ON pr.id = ev.verification_proof_id
            WHERE r.organization_id = $1 AND r.order_id = $2",
        )
        .bind(organization)
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;

        let ranges_json: Vec<Value> = prefix
            .ranges
            .iter()
            .map(|&(first, end, payment, backing)| {
                json!({
                    "first_atom": first.to_string(),
                    "end_atom": end.to_string(),
                    "credit_atoms": (end - first).to_string(),
                    "payment_nanos": payment.to_string(),
                    "backing_nanos": backing.to_string(),
                })
            })
            .collect();

        Ok(Some(json!({
            "order_id": lot.order_id,
            "lot_id": lot.id,
            "definition_revision": lot.definition_revision.to_string(),
            "name": lot.name,
            "display_precision": lot.display_precision,
            "atoms_per_unit": "1000000000",
            "provenance": lot.provenance,
            "cash_backed": lot.backing_nanos > 0,
            "external_transfer_supported": false,
            "payment_notification_verified": notification_proof_count > 0,
            "payment_notification_proof_count": notification_proof_count,
            "payment_currency": lot.payment_currency,
            "processor_minor_unit_nanos": PROCESSOR_MINOR_UNIT_NANOS.to_string(),
            "payment_nanos": lot.payment_nanos.to_string(),
            "backing_nanos": lot.backing_nanos.to_string(),
            "issued_atoms": lot.credit_atoms.to_string(),
            "held_atoms": lot.held_atoms.to_string(),
            "charged_atoms": lot.charged_atoms.to_string(),
            "restored_atoms": lot.restored_atoms.to_string(),
            "reversed_atoms": lot.reversed_atoms.to_string(),
            "available_atoms": prefix.available_atoms.to_string(),
            "available_payment_nanos": prefix.available_payment_nanos.to_string(),
            "available_backing_nanos": prefix.available_backing_nanos.to_string(),
            "requested_atoms": prefix.requested_atoms.to_string(),
            "reversible_atoms": prefix.reversible_atoms.to_string(),
            "refund_payment_nanos": prefix.refund_payment_nanos.to_string(),
            "refund_backing_nanos": prefix.refund_backing_nanos.to_string(),
            "residual_credit_atoms": prefix.residual_credit_atoms.to_string(),
            "residual_payment_nanos": prefix.residual_payment_nanos.to_string(),
            "residual_backing_nanos": prefix.residual_backing_nanos.to_string(),
            "ranges": ranges_json,
            "reversals": reversals,
        })))
    }

    /// Record an immutable purchase reversal on unoccupied ranges of an original
    /// purchase lot. Requires exact processor minor-unit precision with zero
    /// discarded residual atoms or backing.
    pub async fn reverse_customer_unit_purchase(
        &self,
        organization: Uuid,
        order: Uuid,
        credit_atoms: i64,
        reason: &str,
        idempotency_key: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<Option<Value>, StoreError> {
        if credit_atoms <= 0
            || reason.is_empty()
            || reason.trim() != reason
            || reason.chars().count() > 500
            || reason.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidCustomerUnit);
        }
        let mut tx = self.begin_bounded_recording().await?;
        if let OperatorAuditActor::Operator(id) = actor {
            sqlx::query(
                "SELECT id FROM admin_operators WHERE id = $1 AND platform_admin AND revoked_at IS NULL FOR SHARE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Unauthorized)?;
        }
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_unit_lots WHERE organization_id = $1 AND order_id = $2)",
        )
        .bind(organization)
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(None);
        }
        sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        sqlx::query(
            "SELECT organization_id FROM customer_unit_accounts WHERE organization_id = $1 FOR NO KEY UPDATE",
        )
        .bind(organization)
        .fetch_one(&mut *tx)
        .await?;

        let prior: Option<(Uuid, i64, String)> = sqlx::query_as(
            "SELECT id, credit_atoms, reason
             FROM customer_unit_purchase_reversals
             WHERE organization_id = $1 AND order_id = $2 AND idempotency_key = $3",
        )
        .bind(organization)
        .bind(order)
        .bind(idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((id, saved_atoms, saved_reason)) = prior {
            if saved_atoms != credit_atoms || saved_reason != reason {
                return Err(StoreError::Conflict);
            }
            let receipt = load_reversal_receipt(&mut tx, order, id).await?;
            crate::commit_tx(tx).await?;
            return Ok(Some(receipt));
        }

        let Some((lot, unoccupied)) = load_purchase_lot(&mut tx, organization, order).await? else {
            return Ok(None);
        };
        let prefix = compute_reversible_prefix(&lot, &unoccupied, Some(credit_atoms))?;
        if prefix.refund_payment_nanos <= 0
            || prefix.refund_payment_nanos % PROCESSOR_MINOR_UNIT_NANOS != 0
            || prefix.reversible_atoms != credit_atoms
            || prefix.residual_credit_atoms != 0
            || prefix.residual_payment_nanos != 0
            || prefix.residual_backing_nanos != 0
        {
            return Err(StoreError::InvalidCustomerUnit);
        }

        let reversal_id = Uuid::new_v4();
        let (actor_kind, actor_operator_id) = actor.kind_and_id();
        sqlx::query(
            "INSERT INTO customer_unit_purchase_reversals (
                id, organization_id, order_id, lot_id, definition_revision, provenance,
                payment_currency, credit_atoms, refund_payment_nanos, refund_backing_nanos,
                reason, idempotency_key, actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        )
        .bind(reversal_id)
        .bind(organization)
        .bind(order)
        .bind(lot.id)
        .bind(lot.definition_revision)
        .bind(&lot.provenance)
        .bind(&lot.payment_currency)
        .bind(credit_atoms)
        .bind(prefix.refund_payment_nanos)
        .bind(prefix.refund_backing_nanos)
        .bind(reason)
        .bind(idempotency_key)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .execute(&mut *tx)
        .await?;

        for (ordinal, &(first_atom, end_atom, payment_nanos, backing_nanos)) in
            prefix.ranges.iter().enumerate()
        {
            sqlx::query(
                "INSERT INTO customer_unit_purchase_reversal_ranges (
                    reversal_id, organization_id, ordinal, lot_id,
                    first_atom, end_atom, payment_nanos, backing_nanos
                ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(reversal_id)
            .bind(organization)
            .bind(ordinal as i64)
            .bind(lot.id)
            .bind(first_atom)
            .bind(end_atom)
            .bind(payment_nanos)
            .bind(backing_nanos)
            .execute(&mut *tx)
            .await?;
        }

        let initial_refund_status =
            if lot.provenance == "simulated" || prefix.refund_backing_nanos <= 0 {
                "simulated_credits_withdrawn"
            } else {
                "awaiting_external_refund"
            };
        let initial_refund_note =
            if lot.provenance == "simulated" || prefix.refund_backing_nanos <= 0 {
                "Simulated or zero-cash-backing credits withdrawn; no external cash transfer"
            } else {
                "Credits reversed locally; external payment channel refund not yet verified"
            };
        sqlx::query(
            "INSERT INTO customer_unit_purchase_refund_events (
                id, reversal_id, organization_id, order_id, sequence, status,
                note, idempotency_key, actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, 1, $5, $6, $7, $8, $9)",
        )
        .bind(Uuid::new_v4())
        .bind(reversal_id)
        .bind(organization)
        .bind(order)
        .bind(initial_refund_status)
        .bind(initial_refund_note)
        .bind(idempotency_key)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .execute(&mut *tx)
        .await?;

        let receipt = load_reversal_receipt(&mut tx, order, reversal_id).await?;
        crate::commit_tx(tx).await?;
        Ok(Some(receipt))
    }

    /// Submit a manual external refund voucher reference for pending verification.
    /// Manual operator input can NEVER confirm an external refund (`confirmed_external_refund`),
    /// cannot alter terminal states, cannot re-submit while already pending/unknown,
    /// and is strictly rejected for simulated or zero-cash-backing lots.
    pub async fn submit_customer_unit_purchase_refund_receipt(
        &self,
        organization: Uuid,
        order: Uuid,
        reversal: Uuid,
        input: CustomerUnitRefundReceiptInput<'_>,
        actor: OperatorAuditActor,
    ) -> Result<Option<Value>, StoreError> {
        if input.expected_revision < 1 {
            return Err(StoreError::InvalidCustomerUnit);
        }
        let external_channel = match input.external_channel {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty()
                    || trimmed != raw
                    || trimmed.chars().count() > 80
                    || trimmed.chars().any(char::is_control)
                {
                    return Err(StoreError::InvalidCustomerUnit);
                }
                Some(trimmed)
            }
            None => None,
        };
        let external_reference = {
            let trimmed = input.external_reference.trim();
            if trimmed.is_empty()
                || trimmed != input.external_reference
                || trimmed.chars().count() > 200
                || trimmed.chars().any(char::is_control)
            {
                return Err(StoreError::InvalidCustomerUnit);
            }
            trimmed
        };
        let note = match input.note {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty()
                    || trimmed != raw
                    || trimmed.chars().count() > 500
                    || trimmed.chars().any(char::is_control)
                {
                    return Err(StoreError::InvalidCustomerUnit);
                }
                Some(trimmed)
            }
            None => None,
        };

        let mut tx = self.begin_bounded_recording().await?;
        if let OperatorAuditActor::Operator(id) = actor {
            sqlx::query(
                "SELECT id FROM admin_operators WHERE id = $1 AND platform_admin AND revoked_at IS NULL FOR SHARE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Unauthorized)?;
        }
        sqlx::query(
            "SELECT organization_id FROM customer_unit_accounts WHERE organization_id = $1 FOR NO KEY UPDATE",
        )
        .bind(organization)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;

        type ReversalMetaRow = (String, i64, Uuid, String, Option<Uuid>);
        let rev_meta: Option<ReversalMetaRow> = sqlx::query_as(
            "SELECT provenance, refund_backing_nanos, idempotency_key, actor_kind, actor_operator_id
             FROM customer_unit_purchase_reversals
             WHERE organization_id = $1 AND order_id = $2 AND id = $3",
        )
        .bind(organization)
        .bind(order)
        .bind(reversal)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((provenance, backing_nanos, rev_idem, rev_actor_kind, rev_actor_op)) = rev_meta
        else {
            return Ok(None);
        };
        if provenance == "simulated" || backing_nanos <= 0 {
            return Err(StoreError::Conflict);
        }

        type PriorEventRow = (String, Option<String>, Option<String>, Option<String>);
        let prior: Option<PriorEventRow> = sqlx::query_as(
            "SELECT status, external_channel, external_reference, note
             FROM customer_unit_purchase_refund_events
             WHERE reversal_id = $1 AND idempotency_key = $2",
        )
        .bind(reversal)
        .bind(input.idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((saved_status, saved_channel, saved_ref, saved_note)) = prior {
            if saved_status != "receipt_submitted_pending_verification"
                || saved_channel.as_deref() != external_channel
                || saved_ref.as_deref() != Some(external_reference)
                || saved_note.as_deref() != note
            {
                return Err(StoreError::Conflict);
            }
            let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
            crate::commit_tx(tx).await?;
            return Ok(Some(receipt));
        }

        let (current_seq, current_status, _) = ensure_baseline_refund_event(
            &mut tx,
            reversal,
            organization,
            order,
            &provenance,
            backing_nanos,
            rev_idem,
            &rev_actor_kind,
            rev_actor_op,
        )
        .await?;

        if current_seq != input.expected_revision {
            return Err(StoreError::Conflict);
        }
        // Only allow submitting a voucher while awaiting external refund or after
        // a definite verified external failure. Pending/unknown states remain frozen,
        // and terminal states cannot transition.
        if !matches!(
            current_status.as_str(),
            "awaiting_external_refund" | "external_refund_failed"
        ) {
            return Err(StoreError::Conflict);
        }

        let next_seq = current_seq.checked_add(1).ok_or(StoreError::Conflict)?;
        let (actor_kind, actor_operator_id) = actor.kind_and_id();
        sqlx::query(
            "INSERT INTO customer_unit_purchase_refund_events (
                id, reversal_id, organization_id, order_id, sequence, status,
                external_channel, external_reference, note, idempotency_key,
                actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, $5, 'receipt_submitted_pending_verification', $6, $7, $8, $9, $10, $11)",
        )
        .bind(Uuid::new_v4())
        .bind(reversal)
        .bind(organization)
        .bind(order)
        .bind(next_seq)
        .bind(external_channel)
        .bind(external_reference)
        .bind(note)
        .bind(input.idempotency_key)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .execute(&mut *tx)
        .await?;

        let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
        crate::commit_tx(tx).await?;
        Ok(Some(receipt))
    }

    /// Look up ANY already-verified external refund proof by `(gateway, merchant, event_id)`
    /// OR `(gateway, merchant, external_refund_id)` regardless of whether the bound reversal
    /// is now terminal (confirmed or unfrozen).
    ///
    /// Callers MUST invoke this BEFORE resolving active non-terminal reversal targets so that:
    /// 1. Legitimate replays (same `event_id`, or another `event_id` for the same
    ///    `external_refund_id` with identical real transaction and outcome) return 2xx
    ///    idempotently without unique-key errors.
    /// 2. Late or conflicting events for an already-settled `external_refund_id` are
    ///    strictly isolated and can NEVER fall through onto a sibling partial reversal
    ///    of the same amount on the same `payment_intent`.
    pub async fn find_recorded_refund_proofs(
        &self,
        gateway: &str,
        merchant: &str,
        event_id: &str,
        external_refund_id: &str,
    ) -> Result<Vec<RecordedRefundProof>, StoreError> {
        type ProofRow = (
            Uuid,
            Uuid,
            Uuid,
            String,
            String,
            String,
            Option<String>,
            String,
            String,
            String,
            String,
            i64,
            String,
            bool,
        );
        let rows: Vec<ProofRow> = sqlx::query_as(
            "SELECT p.id, p.reversal_id, p.order_id, p.gateway, p.merchant,
                    p.original_transaction_ref, txn.provider_charge_id,
                    p.external_refund_id, p.event_id, p.event_type,
                    p.currency, p.amount_nanos, p.outcome, p.livemode
             FROM payment_refund_verification_proofs p
             LEFT JOIN payment_order_external_transactions txn
               ON txn.order_id = p.order_id
              AND txn.gateway = p.gateway
              AND txn.merchant = p.merchant
             WHERE p.gateway = $1
               AND p.merchant = $2
               AND (p.event_id = $3 OR p.external_refund_id = $4)
             LIMIT 2",
        )
        .bind(gateway)
        .bind(merchant)
        .bind(event_id)
        .bind(external_refund_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    proof_id,
                    reversal_id,
                    order_id,
                    gateway,
                    merchant,
                    original_transaction_ref,
                    provider_charge_id,
                    external_refund_id,
                    event_id,
                    event_type,
                    currency,
                    amount_nanos,
                    outcome,
                    livemode,
                )| RecordedRefundProof {
                    proof_id,
                    reversal_id,
                    order_id,
                    gateway,
                    merchant,
                    original_transaction_ref,
                    provider_charge_id,
                    external_refund_id,
                    event_id,
                    event_type,
                    currency,
                    amount_nanos,
                    outcome,
                    livemode,
                },
            )
            .collect())
    }

    /// Look up a cash-backed purchase reversal strictly by its independently
    /// verified upstream payment transaction (`payment_order_external_transactions`),
    /// never by caller-writable refund metadata alone.
    ///
    /// - If the order has no recorded `provider_payment_intent` binding (legacy
    ///   order without original payment_intent), returns `Ok(None)` so the reversal
    ///   remains safely pending.
    /// - If `reversal_id` is supplied (optional disambiguator when multiple partial
    ///   reversals share one order), it must belong to the order bound to that exact
    ///   `provider_payment_intent`.
    /// - If no `reversal_id` is supplied, resolves unambiguously only when exactly
    ///   one active non-terminal cash-backed reversal on that `provider_payment_intent`
    ///   matches `currency` and `amount_nanos`.
    pub async fn purchase_reversal_verification_target_by_payment_intent(
        &self,
        gateway: &str,
        merchant: &str,
        provider_payment_intent: &str,
        currency: &str,
        amount_nanos: i64,
        optional_reversal_id: Option<Uuid>,
    ) -> Result<Option<ReversalVerificationTarget>, StoreError> {
        type TargetRow = (
            Uuid,
            Uuid,
            Uuid,
            String,
            String,
            Option<String>,
            String,
            i64,
        );
        let rows: Vec<TargetRow> = sqlx::query_as(
            "SELECT r.id, r.organization_id, r.order_id, txn.merchant,
                    txn.provider_payment_intent, txn.provider_charge_id,
                    r.payment_currency, r.refund_payment_nanos
             FROM payment_order_external_transactions txn
             JOIN customer_topup_orders o ON o.id = txn.order_id
             JOIN customer_unit_purchase_reversals r ON r.order_id = txn.order_id
             LEFT JOIN LATERAL (
                 SELECT e.status
                 FROM customer_unit_purchase_refund_events e
                 WHERE e.reversal_id = r.id
                 ORDER BY e.sequence DESC
                 LIMIT 1
             ) ev ON TRUE
             WHERE txn.gateway = $1
               AND txn.merchant = $2
               AND txn.provider_payment_intent = $3
               AND o.aggregator = $1
               AND o.merchant = $2
               AND r.provenance = 'purchased'
               AND r.refund_backing_nanos > 0
               AND r.payment_currency = $4
               AND r.refund_payment_nanos = $5
               AND ($6::uuid IS NULL OR r.id = $6)
               AND COALESCE(ev.status, 'awaiting_external_refund') NOT IN (
                   'simulated_credits_withdrawn',
                   'confirmed_external_refund',
                   'external_refund_failed_unfrozen'
               )
             LIMIT 2",
        )
        .bind(gateway)
        .bind(merchant)
        .bind(provider_payment_intent)
        .bind(currency)
        .bind(amount_nanos)
        .bind(optional_reversal_id)
        .fetch_all(&self.pool)
        .await?;
        // Require an exact unambiguous single match; never guess between two
        // identical-amount partial reversals on the same payment_intent.
        if rows.len() != 1 {
            return Ok(None);
        }
        let Some((
            reversal_id,
            organization_id,
            order_id,
            merchant,
            provider_payment_intent,
            provider_charge_id,
            payment_currency,
            refund_payment_nanos,
        )) = rows.into_iter().next()
        else {
            return Ok(None);
        };
        Ok(Some(ReversalVerificationTarget {
            reversal_id,
            organization_id,
            order_id,
            merchant,
            provider_payment_intent,
            provider_charge_id,
            payment_currency,
            refund_payment_nanos,
        }))
    }

    /// System-only: record a cryptographically verified external refund outcome
    /// (succeeded or definitely failed) from an authenticated payment channel
    /// notification or direct merchant refund query.
    ///
    /// Never callable for simulated payments or payment-success notifications.
    /// Terminal states are strictly irreversible.
    pub async fn record_verified_external_refund_proof(
        &self,
        organization: Uuid,
        order: Uuid,
        reversal: Uuid,
        input: VerifiedExternalRefundProofInput<'_>,
    ) -> Result<Option<Value>, StoreError> {
        if input.simulated
            || !matches!(input.gateway, "stripe" | "epay" | "zhifux")
            || input.amount_nanos <= 0
            || input.amount_nanos % PROCESSOR_MINOR_UNIT_NANOS != 0
            || input.external_refund_id.trim().is_empty()
            || input.event_id.trim().is_empty()
            || matches!(
                input.event_type,
                "checkout.session.completed"
                    | "checkout.session.async_payment_succeeded"
                    | "payment_intent.succeeded"
                    | "charge.succeeded"
            )
        {
            return Err(StoreError::InvalidCustomerUnit);
        }
        let failure_reason = if input.succeeded {
            None
        } else {
            let raw = input
                .failure_reason
                .ok_or(StoreError::InvalidCustomerUnit)?;
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || trimmed.chars().count() > 500
                || trimmed.chars().any(char::is_control)
            {
                return Err(StoreError::InvalidCustomerUnit);
            }
            Some(trimmed)
        };

        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "SELECT organization_id FROM customer_unit_accounts WHERE organization_id = $1 FOR NO KEY UPDATE",
        )
        .bind(organization)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;

        type ReversalMetaRow = (String, i64, String, i64, Uuid, String, Option<Uuid>);
        let rev_meta: Option<ReversalMetaRow> = sqlx::query_as(
            "SELECT provenance, refund_backing_nanos, payment_currency, refund_payment_nanos,
                    idempotency_key, actor_kind, actor_operator_id
             FROM customer_unit_purchase_reversals
             WHERE organization_id = $1 AND order_id = $2 AND id = $3",
        )
        .bind(organization)
        .bind(order)
        .bind(reversal)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((
            provenance,
            backing_nanos,
            payment_currency,
            refund_payment_nanos,
            rev_idem,
            rev_actor_kind,
            rev_actor_op,
        )) = rev_meta
        else {
            return Ok(None);
        };
        if provenance != "purchased"
            || backing_nanos <= 0
            || payment_currency != input.currency
            || refund_payment_nanos != input.amount_nanos
        {
            return Err(StoreError::Conflict);
        }

        // Idempotent replay / isolation check on BOTH `(gateway, merchant, event_id)`
        // AND `(gateway, merchant, external_refund_id)` inside the transaction BEFORE
        // checking reversal terminal status, defending against concurrent duplicate
        // webhook deliveries and preventing cross-allocation onto another reversal.
        type ExistingProofRow = (
            Uuid,
            Uuid,
            Uuid,
            String,
            String,
            String,
            String,
            String,
            i64,
            String,
            bool,
        );
        let existing_proofs: Vec<ExistingProofRow> = sqlx::query_as(
            "SELECT id, reversal_id, order_id, original_transaction_ref, external_refund_id,
                    event_id, event_type, currency, amount_nanos, outcome, livemode
             FROM payment_refund_verification_proofs
             WHERE gateway = $1
               AND merchant = $2
               AND (event_id = $3 OR external_refund_id = $4)
             LIMIT 2",
        )
        .bind(input.gateway)
        .bind(input.merchant)
        .bind(input.event_id)
        .bind(input.external_refund_id)
        .fetch_all(&mut *tx)
        .await?;
        let expected_outcome = if input.succeeded {
            "succeeded"
        } else {
            "failed"
        };
        if existing_proofs.len() > 1 {
            return Err(StoreError::Conflict);
        }
        if let Some((
            _,
            proof_rev,
            proof_order,
            proof_orig_ref,
            proof_ext_refund,
            proof_event_id,
            proof_event_type,
            proof_currency,
            proof_amount_nanos,
            proof_outcome,
            proof_livemode,
        )) = existing_proofs.into_iter().next()
        {
            let event_matches =
                proof_event_id != input.event_id || proof_event_type == input.event_type;
            if proof_rev != reversal
                || proof_order != order
                || proof_orig_ref != input.original_transaction_ref
                || proof_ext_refund != input.external_refund_id
                || proof_currency != input.currency
                || proof_amount_nanos != input.amount_nanos
                || proof_outcome != expected_outcome
                || proof_livemode != input.livemode
                || !event_matches
            {
                return Err(StoreError::Conflict);
            }
            let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
            crate::commit_tx(tx).await?;
            return Ok(Some(receipt));
        }

        let (current_seq, current_status, _) = ensure_baseline_refund_event(
            &mut tx,
            reversal,
            organization,
            order,
            &provenance,
            backing_nanos,
            rev_idem,
            &rev_actor_kind,
            rev_actor_op,
        )
        .await?;

        // Terminal states cannot be mutated by any later event.
        if matches!(
            current_status.as_str(),
            "simulated_credits_withdrawn"
                | "confirmed_external_refund"
                | "external_refund_failed_unfrozen"
        ) {
            return Err(StoreError::Conflict);
        }

        let proof_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO payment_refund_verification_proofs (
                id, reversal_id, order_id, gateway, merchant, original_transaction_ref,
                external_refund_id, event_id, event_type, currency, amount_nanos,
                outcome, failure_reason, signature_sha256, payload_sha256, livemode, simulated
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, FALSE)",
        )
        .bind(proof_id)
        .bind(reversal)
        .bind(order)
        .bind(input.gateway)
        .bind(input.merchant)
        .bind(input.original_transaction_ref)
        .bind(input.external_refund_id)
        .bind(input.event_id)
        .bind(input.event_type)
        .bind(input.currency)
        .bind(input.amount_nanos)
        .bind(expected_outcome)
        .bind(failure_reason)
        .bind(input.signature_sha256.as_slice())
        .bind(input.payload_sha256.as_slice())
        .bind(input.livemode)
        .execute(&mut *tx)
        .await?;

        let next_seq = current_seq.checked_add(1).ok_or(StoreError::Conflict)?;
        let next_status = if input.succeeded {
            "confirmed_external_refund"
        } else {
            "external_refund_failed"
        };
        let event_note = if input.succeeded {
            "Verified external refund confirmation received from payment channel"
        } else {
            failure_reason.unwrap_or("Verified external refund failure from payment channel")
        };
        sqlx::query(
            "INSERT INTO customer_unit_purchase_refund_events (
                id, reversal_id, organization_id, order_id, sequence, status,
                external_channel, external_reference, note, verification_proof_id,
                idempotency_key, actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, 'system', NULL)",
        )
        .bind(Uuid::new_v4())
        .bind(reversal)
        .bind(organization)
        .bind(order)
        .bind(next_seq)
        .bind(next_status)
        .bind(input.gateway)
        .bind(input.external_refund_id)
        .bind(event_note)
        .bind(proof_id)
        .bind(proof_id)
        .execute(&mut *tx)
        .await?;

        let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
        crate::commit_tx(tx).await?;
        Ok(Some(receipt))
    }

    /// Explicitly unfreeze a cash-backed purchase reversal ONLY after a definite
    /// verified `external_refund_failed` proof, restoring exact original lot ranges
    /// and transitioning the reversal to terminal `external_refund_failed_unfrozen`.
    pub async fn unfreeze_failed_customer_unit_purchase_refund(
        &self,
        organization: Uuid,
        order: Uuid,
        reversal: Uuid,
        input: UnfreezeFailedPurchaseRefundInput<'_>,
        actor: OperatorAuditActor,
    ) -> Result<Option<Value>, StoreError> {
        let trimmed_reason = input.reason.trim();
        if trimmed_reason.is_empty()
            || trimmed_reason != input.reason
            || trimmed_reason.chars().count() > 500
            || trimmed_reason.chars().any(char::is_control)
            || input.expected_revision < 1
        {
            return Err(StoreError::InvalidCustomerUnit);
        }

        let mut tx = self.begin_bounded_recording().await?;
        if let OperatorAuditActor::Operator(id) = actor {
            sqlx::query(
                "SELECT id FROM admin_operators WHERE id = $1 AND platform_admin AND revoked_at IS NULL FOR SHARE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Unauthorized)?;
        }
        sqlx::query(
            "SELECT organization_id FROM customer_unit_accounts WHERE organization_id = $1 FOR NO KEY UPDATE",
        )
        .bind(organization)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;

        type ReversalMetaRow = (String, i64, Uuid, String, Option<Uuid>);
        let rev_meta: Option<ReversalMetaRow> = sqlx::query_as(
            "SELECT provenance, refund_backing_nanos, idempotency_key, actor_kind, actor_operator_id
             FROM customer_unit_purchase_reversals
             WHERE organization_id = $1 AND order_id = $2 AND id = $3",
        )
        .bind(organization)
        .bind(order)
        .bind(reversal)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((provenance, backing_nanos, rev_idem, rev_actor_kind, rev_actor_op)) = rev_meta
        else {
            return Ok(None);
        };
        if provenance != "purchased" || backing_nanos <= 0 {
            return Err(StoreError::Conflict);
        }

        // Idempotent replay check on release record.
        let prior_release: Option<(Uuid, String)> = sqlx::query_as(
            "SELECT reversal_id, reason
             FROM customer_unit_purchase_reversal_releases
             WHERE organization_id = $1 AND idempotency_key = $2",
        )
        .bind(organization)
        .bind(input.idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((saved_rev, saved_reason)) = prior_release {
            if saved_rev != reversal || saved_reason != trimmed_reason {
                return Err(StoreError::Conflict);
            }
            let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
            crate::commit_tx(tx).await?;
            return Ok(Some(receipt));
        }

        let (current_seq, current_status, proof_id_opt) = ensure_baseline_refund_event(
            &mut tx,
            reversal,
            organization,
            order,
            &provenance,
            backing_nanos,
            rev_idem,
            &rev_actor_kind,
            rev_actor_op,
        )
        .await?;
        if current_seq != input.expected_revision || current_status != "external_refund_failed" {
            return Err(StoreError::Conflict);
        }
        let failure_proof_id = proof_id_opt.ok_or(StoreError::Conflict)?;
        let (actor_kind, actor_operator_id) = actor.kind_and_id();
        sqlx::query(
            "INSERT INTO customer_unit_purchase_reversal_releases (
                reversal_id, organization_id, order_id, failure_proof_id,
                reason, idempotency_key, actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(reversal)
        .bind(organization)
        .bind(order)
        .bind(failure_proof_id)
        .bind(trimmed_reason)
        .bind(input.idempotency_key)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .execute(&mut *tx)
        .await?;

        let next_seq = current_seq.checked_add(1).ok_or(StoreError::Conflict)?;
        sqlx::query(
            "INSERT INTO customer_unit_purchase_refund_events (
                id, reversal_id, organization_id, order_id, sequence, status,
                note, verification_proof_id, idempotency_key, actor_kind, actor_operator_id
            ) VALUES ($1, $2, $3, $4, $5, 'external_refund_failed_unfrozen', $6, $7, $8, $9, $10)",
        )
        .bind(Uuid::new_v4())
        .bind(reversal)
        .bind(organization)
        .bind(order)
        .bind(next_seq)
        .bind(trimmed_reason)
        .bind(failure_proof_id)
        .bind(input.idempotency_key)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .execute(&mut *tx)
        .await?;

        let receipt = load_reversal_receipt(&mut tx, order, reversal).await?;
        crate::commit_tx(tx).await?;
        Ok(Some(receipt))
    }
}
