//! Durable payment intent. Authentication and independent payment verification
//! remain caller obligations; browser return URLs are never payment evidence.
use crate::{Store, StoreError};
use sqlx::FromRow;
use uuid::Uuid;

pub struct TopupInput<'a> {
    pub currency: &'a str,
    pub amount_nanos: i64,
    pub aggregator: &'a str,
    pub merchant: &'a str,
    pub payment_method: &'a str,
    pub idempotency_key: Uuid,
}

/// Internal integration metadata; not a customer API serialization contract.
#[derive(Clone, Debug, FromRow, PartialEq, Eq)]
pub struct TopupOrder {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub account_id: Uuid,
    pub currency: String,
    pub amount_nanos: i64,
    pub aggregator: String,
    pub merchant: String,
    pub payment_method: String,
    pub idempotency_key: Uuid,
}
fn alphanumeric(value: &str, maximum: usize) -> bool {
    !value.is_empty() && value.len() <= maximum && value.bytes().all(|b| b.is_ascii_alphanumeric())
}
impl Store {
    /// Customer-safe saved checkout history. Internal references remain API
    /// routing/cursor values, never display labels. No merchant/procurement data.
    pub async fn customer_topup_history(
        &self,
        organization: Uuid,
        before: Option<Uuid>,
    ) -> Result<(Vec<serde_json::Value>, Option<Uuid>), StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let cursor: Option<(String, Uuid)> = if let Some(id) = before {
            Some(sqlx::query_as("SELECT created_at::text,id FROM customer_topup_orders WHERE organization_id=$1 AND id=$2").bind(organization).bind(id).fetch_optional(&mut *snapshot).await?.ok_or(StoreError::Conflict)?)
        } else {
            None
        };
        let mut rows: Vec<serde_json::Value> =
            sqlx::query_scalar(include_str!("customer_topup_view.sql"))
                .bind(organization)
                .bind(None::<Uuid>)
                .bind(cursor.as_ref().map(|value| value.0.as_str()))
                .bind(cursor.as_ref().map(|value| value.1))
                .fetch_all(&mut *snapshot)
                .await?;
        crate::commit_tx(snapshot).await?;
        let next = if rows.len() > 100 {
            rows.truncate(100);
            rows.last()
                .and_then(|row| row["id"].as_str())
                .and_then(|id| Uuid::parse_str(id).ok())
        } else {
            None
        };
        Ok((rows, next))
    }
    /// Read customer-visible status and checkout from one database snapshot.
    /// Share the history projection so terminal states suppress checkout URLs
    /// consistently. Merchant identity and procurement fields are never selected.
    pub async fn customer_topup_view(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let view = sqlx::query_scalar(include_str!("customer_topup_view.sql"))
            .bind(organization)
            .bind(Some(order))
            .bind(None::<String>)
            .bind(None::<Uuid>)
            .fetch_optional(&mut *snapshot)
            .await?;
        crate::commit_tx(snapshot).await?;
        Ok(view)
    }

    pub async fn customer_topup_closed(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<bool>, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_closures c WHERE c.order_id=o.id) FROM customer_topup_orders o WHERE o.organization_id=$1 AND o.id=$2").bind(organization).bind(order).fetch_optional(&self.pool).await?)
    }

    /// Trusted integration only, after independently querying a closed state
    /// matching saved intent and binding its immutable provider identity.
    pub async fn close_verified_customer_topup(
        &self,
        organization: Uuid,
        order: Uuid,
        platform_reference: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        sqlx::query(
            "SELECT id FROM customer_topup_orders WHERE organization_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(organization)
        .bind(order)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let bound: Option<String> = sqlx::query_scalar(
            "SELECT platform_reference FROM customer_topup_provider_orders WHERE order_id=$1",
        )
        .bind(order)
        .fetch_optional(&mut *tx)
        .await?;
        if bound.as_deref() != Some(platform_reference) {
            return Err(StoreError::Conflict);
        }
        let paid: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_topup_settlements WHERE order_id=$1)",
        )
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        if paid {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO customer_topup_closures(order_id,platform_reference) VALUES($1,$2) ON CONFLICT DO NOTHING").bind(order).bind(platform_reference).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Trusted integration only, after callback signature/intent verification.
    /// Commit receipt before acknowledging; independent query still gates funding.
    pub async fn record_verified_topup_notification(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<(), StoreError> {
        let inserted = sqlx::query("INSERT INTO customer_topup_notifications(order_id) SELECT id FROM customer_topup_orders WHERE organization_id=$1 AND id=$2 ON CONFLICT DO NOTHING")
            .bind(organization).bind(order).execute(&self.pool).await?;
        if inserted.rows_affected() == 0 {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_notifications n JOIN customer_topup_orders o ON o.id=n.order_id WHERE o.organization_id=$1 AND o.id=$2)")
                .bind(organization).bind(order).fetch_one(&self.pool).await?;
            if !exists {
                return Err(StoreError::Conflict);
            }
        }
        Ok(())
    }

    /// Persist immutable cryptographic evidence of a verified payment callback
    /// notification (event id, signature digest, raw payload digest, and mode).
    /// Idempotent on `(gateway, merchant, event_id)`.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_payment_notification_proof(
        &self,
        order: Uuid,
        gateway: &str,
        merchant: &str,
        event_id: &str,
        event_type: &str,
        signature_sha256: &[u8; 32],
        payload_sha256: &[u8; 32],
        livemode: bool,
        simulated: bool,
    ) -> Result<(), StoreError> {
        if !matches!(gateway, "stripe" | "epay" | "zhifux" | "mock")
            || merchant.trim().is_empty()
            || merchant.len() > 200
            || event_id.trim().is_empty()
            || event_id.len() > 255
            || event_type.trim().is_empty()
            || event_type.len() > 128
        {
            return Err(StoreError::InvalidPrice);
        }
        sqlx::query(
            "INSERT INTO payment_notification_proofs (
                id, order_id, gateway, merchant, event_id, event_type,
                signature_sha256, payload_sha256, livemode, simulated
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            ON CONFLICT (gateway, merchant, event_id) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(order)
        .bind(gateway)
        .bind(merchant.trim())
        .bind(event_id.trim())
        .bind(event_type.trim())
        .bind(signature_sha256.as_slice())
        .bind(payload_sha256.as_slice())
        .bind(livemode)
        .bind(simulated)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persist the upstream payment channel's real payment transaction identifier
    /// (e.g., Stripe `pi_...`) captured strictly from a verified non-simulated
    /// original payment event or authenticated merchant query.
    /// Idempotent when identical; conflicting re-binding is rejected.
    pub async fn record_payment_order_external_transaction(
        &self,
        order: Uuid,
        gateway: &str,
        merchant: &str,
        provider_payment_intent: &str,
        provider_charge_id: Option<&str>,
    ) -> Result<(), StoreError> {
        let intent = provider_payment_intent.trim();
        if !matches!(gateway, "stripe" | "epay" | "zhifux")
            || merchant.trim().is_empty()
            || merchant.len() > 200
            || intent.is_empty()
            || intent != provider_payment_intent
            || intent.len() > 255
            || intent.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidPrice);
        }
        let charge = match provider_charge_id {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty()
                    || trimmed != raw
                    || trimmed.len() > 255
                    || trimmed.chars().any(char::is_control)
                {
                    return Err(StoreError::InvalidPrice);
                }
                Some(trimmed)
            }
            None => None,
        };
        let existing: Option<(String, String, String)> = sqlx::query_as(
            "SELECT gateway, merchant, provider_payment_intent
             FROM payment_order_external_transactions
             WHERE order_id = $1",
        )
        .bind(order)
        .fetch_optional(&self.pool)
        .await?;
        if let Some((saved_gw, saved_merchant, saved_pi)) = existing {
            if saved_gw != gateway || saved_merchant != merchant.trim() || saved_pi != intent {
                return Err(StoreError::Conflict);
            }
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO payment_order_external_transactions (
                order_id, gateway, merchant, provider_payment_intent, provider_charge_id
            ) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(order)
        .bind(gateway)
        .bind(merchant.trim())
        .bind(intent)
        .bind(charge)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn customer_topup_paid(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<bool>, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_settlements s WHERE s.order_id=o.id) FROM customer_topup_orders o WHERE o.organization_id=$1 AND o.id=$2")
            .bind(organization).bind(order).fetch_optional(&self.pool).await?)
    }

    /// Bounded keyset recovery read for a trusted configured integration. Only
    /// claimed or bound orders are eligible; a saved intent alone is not sent.
    pub async fn pending_customer_topup(
        &self,
        aggregator: &str,
        merchant: &str,
        after: Option<Uuid>,
    ) -> Result<Option<TopupOrder>, StoreError> {
        Ok(sqlx::query_as("SELECT o.id,o.organization_id,o.account_id,o.currency,o.amount_nanos,o.aggregator,o.merchant,o.payment_method,o.idempotency_key FROM customer_topup_orders o WHERE o.aggregator=$1 AND o.merchant=$2 AND ($3::uuid IS NULL OR o.id>$3) AND NOT EXISTS(SELECT 1 FROM customer_topup_settlements s WHERE s.order_id=o.id) AND NOT EXISTS(SELECT 1 FROM customer_topup_closures c WHERE c.order_id=o.id) AND (EXISTS(SELECT 1 FROM customer_topup_creation_claims c WHERE c.order_id=o.id) OR EXISTS(SELECT 1 FROM customer_topup_provider_orders p WHERE p.order_id=o.id) OR EXISTS(SELECT 1 FROM customer_topup_notifications n WHERE n.order_id=o.id)) ORDER BY o.id LIMIT 1")
            .bind(aggregator).bind(merchant).bind(after).fetch_optional(&self.pool).await?)
    }

    /// Shared merchant query admission. Database time survives gateway restarts
    /// and coordinates replicas. A failed provider call still consumes its slot.
    pub async fn claim_payment_query(
        &self,
        aggregator: &str,
        merchant: &str,
    ) -> Result<bool, StoreError> {
        if !alphanumeric(aggregator, 32)
            || aggregator.bytes().any(|b| b.is_ascii_uppercase())
            || !alphanumeric(merchant, 64)
        {
            return Err(StoreError::InvalidPrice);
        }
        // A contended shared slot must refuse within the recording deadline,
        // before contacting the merchant; only a committed slot permits a query.
        let mut tx = self.begin_bounded_recording().await?;
        let result = sqlx::query("INSERT INTO payment_query_limits(aggregator,merchant,next_query_at) VALUES($1,$2,clock_timestamp()+interval '3 seconds') ON CONFLICT(aggregator,merchant) DO UPDATE SET next_query_at=clock_timestamp()+interval '3 seconds' WHERE payment_query_limits.next_query_at<=clock_timestamp()")
            .bind(aggregator).bind(merchant).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(result.rows_affected() == 1)
    }

    /// Commit once before an external order-creation request. False means an
    /// earlier process may have sent the request: reconcile, do not send again.
    /// A crash between this commit and dispatch intentionally needs recovery.
    pub async fn claim_customer_topup_creation(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<bool, StoreError> {
        // Keep pre-contact contention bounded while preserving the durable
        // claim that prevents repeating an uncertain remote creation.
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        sqlx::query(
            "SELECT id FROM customer_topup_orders WHERE organization_id=$1 AND id=$2 FOR UPDATE",
        )
        .bind(organization)
        .bind(order)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let bound: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_topup_provider_orders WHERE order_id=$1)",
        )
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        if bound {
            return Ok(false);
        }
        let result = sqlx::query("INSERT INTO customer_topup_creation_claims(order_id) VALUES($1) ON CONFLICT DO NOTHING")
            .bind(order).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(result.rows_affected() == 1)
    }

    /// Creation and the immutable merchant configuration must predate recovery.
    pub async fn stripe_creation_matches(
        &self,
        organization: Uuid,
        order: Uuid,
        digest: &[u8; 32],
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_orders o JOIN customer_topup_creation_claims c ON c.order_id=o.id JOIN payment_checkout_verification v ON v.order_id=o.id WHERE o.organization_id=$1 AND o.id=$2 AND o.aggregator='stripe' AND v.gateway='stripe' AND v.configuration_digest=$3)")
            .bind(organization).bind(order).bind(digest.as_slice()).fetch_one(&self.pool).await?)
    }

    /// Trusted callback integration only. Merchant scope comes from the configured
    /// integration, never from a browser company identifier. This read grants no
    /// funding authority: signature and independent paid-query checks follow.
    pub async fn customer_topup_for_callback(
        &self,
        aggregator: &str,
        merchant: &str,
        order: Uuid,
    ) -> Result<Option<TopupOrder>, StoreError> {
        Ok(sqlx::query_as("SELECT id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key FROM customer_topup_orders WHERE id=$1 AND aggregator=$2 AND merchant=$3")
            .bind(order).bind(aggregator).bind(merchant).fetch_optional(&self.pool).await?)
    }

    /// Read immutable provider identity within an authorized company scope.
    /// Missing intent and an unbound intent both return None.
    pub async fn customer_topup_platform_reference(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT p.platform_reference FROM customer_topup_orders o JOIN customer_topup_provider_orders p ON p.order_id=o.id WHERE o.organization_id=$1 AND o.id=$2")
            .bind(organization).bind(order).fetch_optional(&self.pool).await?)
    }

    /// Create intent in an existing account. Retried intent must match every field.
    pub async fn create_customer_topup(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
    ) -> Result<TopupOrder, StoreError> {
        self.create_customer_topup_inner(organization, input, None, None, None, None, None)
            .await
    }

    /// EPay checkout pins the loaded configuration revision (zero means deployment
    /// configuration). Serialize with configuration replacement before saving intent.
    pub async fn create_customer_topup_with_payment_revision(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        revision: i64,
    ) -> Result<TopupOrder, StoreError> {
        if input.aggregator != "epay" || revision < 0 {
            return Err(StoreError::Conflict);
        }
        self.create_customer_topup_inner(
            organization,
            input,
            Some(revision),
            None,
            None,
            None,
            None,
        )
        .await
    }

    /// Gateway intent creation rechecks the member after configuration/account
    /// lock waits. Internal payment adapters may use the unscoped methods above.
    pub async fn create_authorized_customer_topup(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        configuration_revision: Option<i64>,
        member: Option<crate::OperatorPrincipal>,
    ) -> Result<TopupOrder, StoreError> {
        if configuration_revision.is_some_and(|revision| revision < 0 || input.aggregator != "epay")
        {
            return Err(StoreError::Conflict);
        }
        self.create_customer_topup_inner(
            organization,
            input,
            configuration_revision,
            member,
            None,
            None,
            None,
        )
        .await
    }

    /// Atomically save a classic EPay intent and its locally generated checkout.
    /// The builder must only format/sign locally; it must not perform network I/O.
    /// Replays retain existing links and may complete legacy intents without one.
    pub async fn create_authorized_epay_checkout(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        revision: i64,
        member: Option<crate::OperatorPrincipal>,
        build: &(dyn Fn(Uuid) -> Result<String, StoreError> + Send + Sync),
    ) -> Result<TopupOrder, StoreError> {
        if input.aggregator != "epay" || input.currency != "CNY" || revision < 0 {
            return Err(StoreError::Conflict);
        }
        self.create_customer_topup_inner(
            organization,
            input,
            Some(revision),
            member,
            Some(build),
            None,
            None,
        )
        .await
    }

    /// Capture effective configuration in the same transaction as the first local checkout.
    pub async fn create_authorized_epay_checkout_with_evidence(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        revision: i64,
        member: Option<crate::OperatorPrincipal>,
        digest: &[u8; 32],
        build: &(dyn Fn(Uuid) -> Result<String, StoreError> + Send + Sync),
    ) -> Result<TopupOrder, StoreError> {
        self.create_authorized_epay_checkout_with_quote(
            organization,
            input,
            revision,
            member,
            digest,
            build,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_authorized_epay_checkout_with_quote(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        revision: i64,
        member: Option<crate::OperatorPrincipal>,
        digest: &[u8; 32],
        build: &(dyn Fn(Uuid) -> Result<String, StoreError> + Send + Sync),
        quote: Option<Uuid>,
    ) -> Result<TopupOrder, StoreError> {
        if input.aggregator != "epay" || input.currency != "CNY" || revision < 0 {
            return Err(StoreError::Conflict);
        }
        self.create_customer_topup_inner(
            organization,
            input,
            Some(revision),
            member,
            Some(build),
            Some(digest),
            quote,
        )
        .await
    }

    /// Explicit quote binding for the customer checkout path. Currency mode
    /// rejects a quote; Credits mode requires one. Neither mode is inferred.
    pub async fn create_authorized_customer_topup_with_quote(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        configuration_revision: Option<i64>,
        member: Option<crate::OperatorPrincipal>,
        quote: Option<Uuid>,
    ) -> Result<TopupOrder, StoreError> {
        if configuration_revision.is_some_and(|revision| revision < 0 || input.aggregator != "epay")
        {
            return Err(StoreError::Conflict);
        }
        self.create_customer_topup_inner(
            organization,
            input,
            configuration_revision,
            member,
            None,
            None,
            quote,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_customer_topup_inner(
        &self,
        organization: Uuid,
        input: &TopupInput<'_>,
        configuration_revision: Option<i64>,
        member: Option<crate::OperatorPrincipal>,
        checkout: Option<&(dyn Fn(Uuid) -> Result<String, StoreError> + Send + Sync)>,
        evidence: Option<&[u8; 32]>,
        quote: Option<Uuid>,
    ) -> Result<TopupOrder, StoreError> {
        if input.amount_nanos <= 0
            || input.currency.len() != 3
            || !input.currency.bytes().all(|b| b.is_ascii_uppercase())
            || !alphanumeric(input.aggregator, 32)
            || input.aggregator.bytes().any(|b| b.is_ascii_uppercase())
            || !alphanumeric(input.merchant, 64)
            || input.payment_method.is_empty()
            || input.payment_method.len() > 64
            || !input
                .payment_method
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let billing_mode: String = sqlx::query_scalar(
            "SELECT billing_mode FROM customer_unit_configuration WHERE singleton FOR SHARE",
        )
        .fetch_one(&mut *tx)
        .await?;
        if let Some(expected) = configuration_revision {
            sqlx::query("SELECT pg_advisory_xact_lock_shared(716553)")
                .execute(&mut *tx)
                .await?;
            let current: Option<i64> = sqlx::query_scalar(
                "SELECT revision FROM payment_gateway_configuration WHERE gateway='epay'",
            )
            .fetch_optional(&mut *tx)
            .await?;
            if current.unwrap_or(0) != expected {
                return Err(StoreError::Conflict);
            }
        }

        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let account:Uuid=sqlx::query_scalar("SELECT id FROM customer_balance_accounts WHERE organization_id=$1 AND currency=$2 FOR NO KEY UPDATE").bind(organization).bind(input.currency).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        if let Some(member) = member {
            Self::authorize_company_writer_in_tx(&mut tx, organization, member).await?;
        }
        let prior:Option<TopupOrder>=sqlx::query_as("SELECT id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key FROM customer_topup_orders WHERE organization_id=$1 AND idempotency_key=$2").bind(organization).bind(input.idempotency_key).fetch_optional(&mut *tx).await?;
        if let Some(prior) = prior {
            let saved_quote: Option<Uuid> =
                sqlx::query_scalar("SELECT quote_id FROM customer_unit_topups WHERE order_id=$1")
                    .bind(prior.id)
                    .fetch_optional(&mut *tx)
                    .await?;
            if saved_quote != quote {
                return Err(StoreError::Conflict);
            }
            if prior.account_id != account
                || prior.currency != input.currency
                || prior.amount_nanos != input.amount_nanos
                || prior.aggregator != input.aggregator
                || prior.merchant != input.merchant
                || prior.payment_method != input.payment_method
            {
                return Err(StoreError::Conflict);
            }
            if let Some(build) = checkout {
                Self::complete_local_epay_checkout(&mut tx, &prior, build, evidence).await?;
                crate::commit_tx(tx).await?;
            }
            return Ok(prior);
        }
        if (billing_mode == "credits") != quote.is_some() {
            return Err(StoreError::Conflict);
        }
        let order = TopupOrder {
            id: Uuid::new_v4(),
            organization_id: organization,
            account_id: account,
            currency: input.currency.into(),
            amount_nanos: input.amount_nanos,
            aggregator: input.aggregator.into(),
            merchant: input.merchant.into(),
            payment_method: input.payment_method.into(),
            idempotency_key: input.idempotency_key,
        };
        sqlx::query("INSERT INTO customer_topup_orders(id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(order.id).bind(organization).bind(account).bind(&order.currency).bind(order.amount_nanos).bind(&order.aggregator).bind(&order.merchant).bind(&order.payment_method).bind(order.idempotency_key).execute(&mut *tx).await?;
        if let Some(quote_id) = quote {
            let valid: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM customer_unit_purchase_quotes q
                 WHERE q.id=$1 AND q.organization_id=$2 AND q.payment_currency=$3
                   AND q.payment_nanos=$4 AND q.expires_at>clock_timestamp()
                   AND NOT EXISTS(SELECT 1 FROM customer_unit_topups t WHERE t.quote_id=q.id))",
            )
            .bind(quote_id)
            .bind(organization)
            .bind(&order.currency)
            .bind(order.amount_nanos)
            .fetch_one(&mut *tx)
            .await?;
            if !valid {
                return Err(StoreError::Conflict);
            }
            sqlx::query("INSERT INTO customer_unit_topups(order_id,organization_id,quote_id) VALUES($1,$2,$3)")
                .bind(order.id).bind(organization).bind(quote_id).execute(&mut *tx).await?;
        }
        if let Some(build) = checkout {
            Self::complete_local_epay_checkout(&mut tx, &order, build, evidence).await?;
        }
        crate::commit_tx(tx).await?;
        Ok(order)
    }

    /// Read saved intent using authorized company scope, before payment verification.
    pub async fn customer_topup(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<TopupOrder>, StoreError> {
        Ok(sqlx::query_as("SELECT id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key FROM customer_topup_orders WHERE organization_id=$1 AND id=$2").bind(organization).bind(order).fetch_optional(&self.pool).await?)
    }

    /// Save a validated creation response; provider identities cannot be rebound.
    pub async fn bind_customer_topup_provider(
        &self,
        organization: Uuid,
        order: Uuid,
        platform_reference: &str,
    ) -> Result<(), StoreError> {
        self.bind_customer_topup_response(organization, order, platform_reference, None)
            .await
    }

    /// Trusted integration only: transport must validate the configured checkout
    /// origin before this atomic identity/URL write. Neither record grants funds.
    pub async fn bind_customer_topup_checkout(
        &self,
        organization: Uuid,
        order: Uuid,
        platform_reference: &str,
        checkout_url: &str,
    ) -> Result<(), StoreError> {
        self.bind_customer_topup_response(
            organization,
            order,
            platform_reference,
            Some(checkout_url),
        )
        .await
    }

    /// Trusted classic EPay integration: save the validated merchant-order URL
    /// before the provider assigns a payment reference. This grants no funds.
    pub async fn save_epay_merchant_checkout(
        &self,
        organization: Uuid,
        order: Uuid,
        checkout_url: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        Self::save_epay_checkout_in_tx(&mut tx, organization, order, checkout_url).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    async fn complete_local_epay_checkout(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        order: &TopupOrder,
        build: &(dyn Fn(Uuid) -> Result<String, StoreError> + Send + Sync),
        evidence: Option<&[u8; 32]>,
    ) -> Result<(), StoreError> {
        let complete: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_checkout WHERE order_id=$1) OR EXISTS(SELECT 1 FROM customer_topup_settlements WHERE order_id=$1) OR EXISTS(SELECT 1 FROM customer_topup_closures WHERE order_id=$1)")
            .bind(order.id).fetch_one(&mut **tx).await?;
        if !complete {
            let url = build(order.id)?;
            Self::save_epay_checkout_in_tx(tx, order.organization_id, order.id, &url).await?;
            if let Some(digest) = evidence {
                sqlx::query("INSERT INTO payment_checkout_verification(order_id,gateway,configuration_digest) VALUES($1,'epay',$2)")
                    .bind(order.id).bind(digest.as_slice()).execute(&mut **tx).await?;
            }
        }
        Ok(())
    }

    async fn save_epay_checkout_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        organization: Uuid,
        order: Uuid,
        checkout_url: &str,
    ) -> Result<(), StoreError> {
        let url = url::Url::parse(checkout_url).map_err(|_| StoreError::InvalidPrice)?;
        if checkout_url.len() > 2048
            || url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || !url.path().ends_with("/submit.php")
        {
            return Err(StoreError::InvalidPrice);
        }
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_orders WHERE id=$1 AND organization_id=$2 AND aggregator='epay' AND currency='CNY')")
            .bind(order).bind(organization).fetch_one(&mut **tx).await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO customer_topup_checkout(order_id,checkout_url) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(order).bind(checkout_url).execute(&mut **tx).await?;
        let saved: String = sqlx::query_scalar(
            "SELECT checkout_url FROM customer_topup_checkout WHERE order_id=$1",
        )
        .bind(order)
        .fetch_one(&mut **tx)
        .await?;
        if saved != checkout_url {
            return Err(StoreError::Conflict);
        }
        Ok(())
    }

    pub async fn customer_topup_checkout(
        &self,
        organization: Uuid,
        order: Uuid,
    ) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT c.checkout_url FROM customer_topup_checkout c JOIN customer_topup_orders o ON o.id=c.order_id WHERE o.organization_id=$1 AND o.id=$2")
            .bind(organization).bind(order).fetch_optional(&self.pool).await?)
    }

    async fn bind_customer_topup_response(
        &self,
        organization: Uuid,
        order: Uuid,
        platform_reference: &str,
        checkout_url: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let (aggregator,merchant):(String,String)=sqlx::query_as("SELECT aggregator,merchant FROM customer_topup_orders WHERE organization_id=$1 AND id=$2 FOR UPDATE").bind(organization).bind(order).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        if let Some(checkout_url) = checkout_url {
            let url = url::Url::parse(checkout_url).map_err(|_| StoreError::InvalidPrice)?;
            let adapter_valid = if aggregator == "stripe" {
                checkout_url.len() <= 8192
                    && url.host_str() == Some("checkout.stripe.com")
                    && url.port().is_none()
            } else {
                checkout_url.len() <= 2048 && url.fragment().is_none()
            };
            if !adapter_valid
                || url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(StoreError::InvalidPrice);
            }
        }
        let valid_reference = if aggregator == "stripe" {
            platform_reference.len() <= 255
                && platform_reference
                    .strip_prefix("cs_")
                    .is_some_and(|suffix| {
                        !suffix.is_empty()
                            && suffix
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    })
        } else if aggregator == "epay" {
            (1..=128).contains(&platform_reference.len())
                && platform_reference
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
        } else {
            alphanumeric(platform_reference, 128)
        };
        if !valid_reference {
            return Err(StoreError::InvalidPrice);
        }
        let prior: Option<String> = sqlx::query_scalar(
            "SELECT platform_reference FROM customer_topup_provider_orders WHERE order_id=$1",
        )
        .bind(order)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(prior) = prior {
            if prior != platform_reference {
                return Err(StoreError::Conflict);
            }
        } else {
            let result=sqlx::query("INSERT INTO customer_topup_provider_orders(order_id,aggregator,merchant,platform_reference) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING").bind(order).bind(aggregator).bind(merchant).bind(platform_reference).execute(&mut *tx).await?;
            if result.rows_affected() != 1 {
                return Err(StoreError::Conflict);
            }
        }
        if let Some(checkout_url) = checkout_url {
            sqlx::query("INSERT INTO customer_topup_checkout(order_id,checkout_url) VALUES($1,$2) ON CONFLICT DO NOTHING")
                .bind(order).bind(checkout_url).execute(&mut *tx).await?;
            let saved: String = sqlx::query_scalar(
                "SELECT checkout_url FROM customer_topup_checkout WHERE order_id=$1",
            )
            .bind(order)
            .fetch_one(&mut *tx)
            .await?;
            if saved != checkout_url {
                return Err(StoreError::Conflict);
            }
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Trusted payment integration only, after independent paid-order verification.
    /// Monetary funding entry or Credits lot, globally unique receipt and order
    /// settlement commit together. The returned internal reference is the entry
    /// or lot, never a customer-visible display identifier.
    pub async fn settle_verified_customer_topup(
        &self,
        organization: Uuid,
        order: Uuid,
        platform_reference: &str,
        verified_amount_nanos: i64,
    ) -> Result<Uuid, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        // Same lock order as funding/policy writes: company, order, then account.
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let saved:TopupOrder=sqlx::query_as("SELECT id,organization_id,account_id,currency,amount_nanos,aggregator,merchant,payment_method,idempotency_key FROM customer_topup_orders WHERE organization_id=$1 AND id=$2 FOR UPDATE").bind(organization).bind(order).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        let closed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_topup_closures WHERE order_id=$1)",
        )
        .bind(order)
        .fetch_one(&mut *tx)
        .await?;
        if closed {
            return Err(StoreError::Conflict);
        }
        let bound: Option<String> = sqlx::query_scalar(
            "SELECT platform_reference FROM customer_topup_provider_orders WHERE order_id=$1",
        )
        .bind(order)
        .fetch_optional(&mut *tx)
        .await?;
        if bound.as_deref() != Some(platform_reference)
            || verified_amount_nanos != saved.amount_nanos
        {
            return Err(StoreError::Conflict);
        }
        let prior: Option<Uuid> =
            sqlx::query_scalar("SELECT COALESCE(entry_id,unit_lot_id) FROM customer_topup_settlements WHERE order_id=$1")
                .bind(order)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(entry) = prior {
            return Ok(entry);
        }
        let unit_quote: Option<(i64, i64)> = sqlx::query_as(
            "SELECT q.credit_atoms,r.definition_revision FROM customer_unit_topups t
             JOIN customer_unit_purchase_quotes q ON q.id=t.quote_id
             JOIN customer_unit_purchase_rules r ON r.revision=q.rule_revision
             WHERE t.order_id=$1 AND t.organization_id=$2",
        )
        .bind(order)
        .bind(organization)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((credit_atoms, definition_revision)) = unit_quote {
            sqlx::query("INSERT INTO customer_unit_accounts(organization_id) VALUES($1) ON CONFLICT DO NOTHING")
                .bind(organization).execute(&mut *tx).await?;
            sqlx::query("SELECT organization_id FROM customer_unit_accounts WHERE organization_id=$1 FOR NO KEY UPDATE")
                .bind(organization).fetch_one(&mut *tx).await?;
            let lot = Uuid::new_v4();
            let channel = format!("{}:{}", saved.aggregator, saved.merchant);
            let simulated: bool = sqlx::query_scalar("SELECT niu_simulated_payment($1,$2)")
                .bind(&channel)
                .bind(platform_reference)
                .fetch_one(&mut *tx)
                .await?;
            let provenance = if simulated { "simulated" } else { "purchased" };
            let backing = if simulated { 0 } else { saved.amount_nanos };
            sqlx::query(
                "INSERT INTO customer_unit_lots
                (id,organization_id,order_id,definition_revision,credit_atoms,provenance,
                 payment_currency,payment_nanos,backing_nanos) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
            )
            .bind(lot)
            .bind(organization)
            .bind(order)
            .bind(definition_revision)
            .bind(credit_atoms)
            .bind(provenance)
            .bind(&saved.currency)
            .bind(saved.amount_nanos)
            .bind(backing)
            .execute(&mut *tx)
            .await?;
            let inserted = sqlx::query("INSERT INTO customer_unit_funding_receipts
                (channel,payment_reference,organization_id,account_id,currency,unit_lot_id,amount_nanos)
                VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
                .bind(channel).bind(platform_reference).bind(organization).bind(saved.account_id)
                .bind(&saved.currency).bind(lot).bind(saved.amount_nanos).execute(&mut *tx).await?;
            if inserted.rows_affected() != 1 {
                return Err(StoreError::Conflict);
            }
            sqlx::query(
                "INSERT INTO customer_topup_settlements
                (order_id,organization_id,account_id,currency,unit_lot_id) VALUES($1,$2,$3,$4,$5)",
            )
            .bind(order)
            .bind(organization)
            .bind(saved.account_id)
            .bind(&saved.currency)
            .bind(lot)
            .execute(&mut *tx)
            .await?;
            Self::record_verified_signed_notification_digests(&mut tx, order).await?;
            crate::commit_tx(tx).await?;
            return Ok(lot);
        }
        sqlx::query("SELECT id FROM customer_balance_accounts WHERE id=$1 FOR NO KEY UPDATE")
            .bind(saved.account_id)
            .fetch_one(&mut *tx)
            .await?;
        let channel = format!("{}:{}", saved.aggregator, saved.merchant);
        let entry = Uuid::new_v4();
        sqlx::query("INSERT INTO customer_balance_entries(id,organization_id,account_id,currency,kind,amount_nanos,idempotency_key) VALUES($1,$2,$3,$4,'funding',$5,$6)").bind(entry).bind(organization).bind(saved.account_id).bind(&saved.currency).bind(saved.amount_nanos).bind(order).execute(&mut *tx).await?;
        let receipt=sqlx::query("INSERT INTO customer_funding_receipts(channel,payment_reference,organization_id,account_id,currency,entry_id,amount_nanos) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING").bind(channel).bind(platform_reference).bind(organization).bind(saved.account_id).bind(&saved.currency).bind(entry).bind(saved.amount_nanos).execute(&mut *tx).await?;
        if receipt.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO customer_topup_settlements(order_id,organization_id,account_id,currency,entry_id) VALUES($1,$2,$3,$4,$5)").bind(order).bind(organization).bind(saved.account_id).bind(&saved.currency).bind(entry).execute(&mut *tx).await?;
        Self::record_verified_signed_notification_digests(&mut tx, order).await?;
        crate::commit_tx(tx).await?;
        Ok(entry)
    }

    /// A signed ZhifuX notification can arrive before settlement. Materialize
    /// that configuration digest in the settlement transaction so readiness
    /// does not need a later callback worker write to become positive.
    async fn record_verified_signed_notification_digests(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        order: Uuid,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO payment_verified_callback_digests(gateway,configuration_digest,verified_at) \
             SELECT b.gateway,b.configuration_digest,statement_timestamp() \
             FROM payment_checkout_verification b \
             JOIN payment_signed_notifications n ON n.order_id=b.order_id \
             WHERE b.order_id=$1 AND b.gateway='zhifux' \
             ON CONFLICT (gateway,configuration_digest) DO UPDATE \
             SET verified_at=GREATEST(payment_verified_callback_digests.verified_at,EXCLUDED.verified_at)",
        )
        .bind(order)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}
