//! Retail billing: independent from upstream costs and supplier earnings.
use crate::{ProviderOfferInput, Store, StoreError, TenantScope, TokenRates};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

/// Explicit category edits; outer None means omitted, inner None clears the rate.
#[derive(Default)]
pub struct CustomerCategoryRates<'a> {
    pub cached_prompt: Option<Option<&'a str>>,
    pub cache_write_prompt: Option<Option<&'a str>>,
    pub reasoning_completion: Option<Option<&'a str>>,
}

/// Complete publication intent; discount provenance never alters runtime arithmetic.
pub struct CustomerTariffPublication<'a> {
    pub categories: CustomerCategoryRates<'a>,
    pub minimum_charge_nanos: Option<&'a str>,
    pub request_fee_nanos: Option<&'a str>,
    pub context_tiers: Option<&'a [crate::ContextPriceTier]>,
    pub discount_baseline_revision: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
pub(crate) struct PlatformCompanyRecord {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub account_kind: String,
    pub created_at: String,
}

impl Store {
    /// Same-snapshot retail charge-to-ledger reconciliation; never mutates money.
    /// Only prepaid-bound attempts participate; legacy invoices are independent.
    pub async fn customer_charge_reconciliation(
        &self,
        organization: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        Ok(sqlx::query_scalar(r#"
WITH accounts AS MATERIALIZED (
    SELECT id,currency FROM customer_balance_accounts WHERE organization_id=$1
), charges AS MATERIALIZED (
    SELECT attempt_id,currency,amount_nanos FROM customer_charges WHERE organization_id=$1
    UNION ALL
    SELECT attempt_id,currency,amount_nanos FROM customer_media_charges WHERE organization_id=$1
), expected AS MATERIALIZED (
    SELECT b.account_id,c.attempt_id,SUM(c.amount_nanos::numeric) AS amount,COUNT(*) AS sources
    FROM charges c JOIN customer_attempt_balance_accounts b
      ON b.attempt_id=c.attempt_id AND b.currency=c.currency AND b.organization_id=$1
    JOIN accounts a ON a.id=b.account_id
    GROUP BY b.account_id,c.attempt_id
), posted AS MATERIALIZED (
    SELECT account_id,attempt_id,-amount_nanos::numeric AS amount
    FROM customer_balance_entries WHERE organization_id=$1 AND kind='charge'
), compared AS MATERIALIZED (
    SELECT COALESCE(e.account_id,p.account_id) AS account_id,
      e.attempt_id AS expected_attempt,p.attempt_id AS posted_attempt,
      e.amount AS expected_amount,p.amount AS posted_amount,e.sources
    FROM expected e FULL JOIN posted p USING(account_id,attempt_id)
)
SELECT jsonb_build_object(
    'currency',a.currency,'observed_at',statement_timestamp(),
    'charge_records',(SELECT COUNT(*)::text FROM expected e WHERE e.account_id=a.id),
    'completed_unaccrued_attempts',(SELECT COUNT(*)::text FROM customer_attempt_balance_accounts b
      JOIN attempts t ON t.id=b.attempt_id AND t.organization_id=b.organization_id AND t.project_id=b.project_id
      WHERE b.account_id=a.id AND b.organization_id=$1 AND t.execution='confirmed_completed'
        AND NOT EXISTS(SELECT 1 FROM charges c WHERE c.attempt_id=t.id)),
    'expected_charge_nanos',COALESCE((SELECT SUM(e.amount) FROM expected e WHERE e.account_id=a.id),0)::text,
    'posted_charge_nanos',COALESCE((SELECT SUM(p.amount) FROM posted p WHERE p.account_id=a.id),0)::text,
    'missing_charge_entries',(SELECT COUNT(*)::text FROM compared c WHERE c.account_id=a.id AND c.expected_amount>0 AND c.posted_attempt IS NULL),
    'mismatched_charge_entries',(SELECT COUNT(*)::text FROM compared c WHERE c.account_id=a.id AND c.expected_attempt IS NOT NULL AND c.posted_attempt IS NOT NULL AND c.expected_amount<>c.posted_amount),
    'unexpected_charge_entries',(SELECT COUNT(*)::text FROM compared c WHERE c.account_id=a.id AND c.expected_attempt IS NULL),
    'duplicate_charge_sources',(SELECT COUNT(*)::text FROM expected e WHERE e.account_id=a.id AND e.sources>1),
    'settled_open_reservations',(SELECT COUNT(*)::text FROM customer_balance_reservations h
      JOIN expected e ON e.account_id=h.account_id AND e.attempt_id=h.attempt_id
      LEFT JOIN posted p ON p.account_id=e.account_id AND p.attempt_id=e.attempt_id
      WHERE h.account_id=a.id AND h.released_at IS NULL AND (e.amount=0 OR e.amount=p.amount))
) FROM accounts a ORDER BY a.currency
"#).bind(organization).fetch_all(&self.pool).await?)
    }

    /// Customer onboarding creates company ownership and its zero-funded account
    /// atomically. Existing legacy organizations are never silently converted.
    pub async fn create_prepaid_organization(
        &self,
        name: &str,
        currency: &str,
    ) -> Result<Uuid, StoreError> {
        self.create_prepaid_organization_with_key(name, currency, None)
            .await
    }

    pub(crate) async fn create_prepaid_organization_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        name: &str,
        currency: &str,
    ) -> Result<Uuid, StoreError> {
        Self::create_prepaid_organization_in_tx_with_kind(tx, name, currency, "organization").await
    }

    pub(crate) async fn create_prepaid_organization_in_tx_with_kind(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        name: &str,
        currency: &str,
        account_kind: &str,
    ) -> Result<Uuid, StoreError> {
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(StoreError::InvalidPrice);
        }
        if !matches!(account_kind, "personal" | "organization") {
            return Err(StoreError::InvalidPrice);
        }
        let organization = Uuid::new_v4();
        let base_slug = crate::workspace_creation::workspace_slug_from_name(name);
        let slug: String = sqlx::query_scalar("SELECT niu_available_organization_slug($1)")
            .bind(base_slug)
            .fetch_one(&mut **tx)
            .await?;
        sqlx::query("INSERT INTO organizations(id,name,slug,account_kind) VALUES($1,$2,$3,$4)")
            .bind(organization)
            .bind(name)
            .bind(slug)
            .bind(account_kind)
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "INSERT INTO customer_balance_accounts(id,organization_id,currency) VALUES($1,$2,$3)",
        )
        .bind(Uuid::new_v4())
        .bind(organization)
        .bind(currency)
        .execute(&mut **tx)
        .await?;
        Ok(organization)
    }

    /// Latest 100 customer ledger entries. UUIDs are API routing references;
    /// product surfaces must render meaningful type/date/amount instead.
    pub async fn customer_balance_transactions(
        &self,
        organization: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        Ok(self
            .customer_balance_transaction_page(organization, None)
            .await?
            .0)
    }

    /// Immutable ledger keyset, validated against the requested company.
    pub async fn customer_balance_transaction_page(
        &self,
        organization: Uuid,
        before: Option<Uuid>,
    ) -> Result<(Vec<Value>, Option<Uuid>), StoreError> {
        self.customer_balance_transaction_page_filtered(organization, before, None, None)
            .await
    }

    /// Cursor and rows share one snapshot and the same company/filter scope.
    pub async fn customer_balance_transaction_page_filtered(
        &self,
        organization: Uuid,
        before: Option<Uuid>,
        currency: Option<&str>,
        kind: Option<&str>,
    ) -> Result<(Vec<Value>, Option<Uuid>), StoreError> {
        if currency.is_some_and(|v| v.len() != 3 || !v.bytes().all(|b| b.is_ascii_uppercase()))
            || kind.is_some_and(|v| {
                !matches!(
                    v,
                    "funding" | "charge" | "refund" | "funding_reversal" | "adjustment"
                )
            })
        {
            return Err(StoreError::InvalidPrice);
        }
        let (valid_cursor, rows): (bool, Value) =
            sqlx::query_as(include_str!("balance_transactions.sql"))
                .bind(organization)
                .bind(before)
                .bind(currency)
                .bind(kind)
                .fetch_one(&self.pool)
                .await?;
        if !valid_cursor {
            return Err(StoreError::Conflict);
        }
        let mut entries = rows.as_array().ok_or(StoreError::Conflict)?.clone();
        let next = if entries.len() > 100 {
            entries.truncate(100);
            Some(
                Uuid::parse_str(entries[99]["id"].as_str().ok_or(StoreError::Conflict)?)
                    .map_err(|_| StoreError::Conflict)?,
            )
        } else {
            None
        };
        Ok((entries, next))
    }

    /// Trusted administration records a balance refund or settled-funding
    /// reversal. This never executes an external payment or changes charges.
    pub async fn reverse_customer_balance_entry(
        &self,
        organization: Uuid,
        original: Uuid,
        amount_nanos: i64,
        idempotency_key: Uuid,
    ) -> Result<Uuid, StoreError> {
        if amount_nanos <= 0 {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let row=sqlx::query("SELECT e.account_id,e.currency,e.kind,e.amount_nanos FROM customer_balance_entries e JOIN customer_balance_accounts a ON a.id=e.account_id AND a.organization_id=e.organization_id WHERE e.id=$1 AND e.organization_id=$2 FOR NO KEY UPDATE OF a")
            .bind(original).bind(organization).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        let account: Uuid = row.get("account_id");
        let currency: String = row.get("currency");
        let original_kind: String = row.get("kind");
        let kind = match original_kind.as_str() {
            "funding" => "funding_reversal",
            "charge" => "refund",
            _ => return Err(StoreError::Conflict),
        };
        let signed = if kind == "refund" {
            amount_nanos
        } else {
            -amount_nanos
        };
        let prior:Option<(Uuid,String,i64,Option<Uuid>)>=sqlx::query_as("SELECT id,kind,amount_nanos,reverses_entry_id FROM customer_balance_entries WHERE account_id=$1 AND idempotency_key=$2 AND kind<>'charge'")
            .bind(account).bind(idempotency_key).fetch_optional(&mut *tx).await?;
        if let Some((id, saved_kind, saved_amount, saved_original)) = prior {
            return if saved_kind == kind
                && saved_amount == signed
                && saved_original == Some(original)
            {
                Ok(id)
            } else {
                Err(StoreError::Conflict)
            };
        }
        let limit = row
            .get::<i64, _>("amount_nanos")
            .checked_abs()
            .ok_or(StoreError::InvalidPrice)?;
        let within_limit:bool=sqlx::query_scalar("SELECT COALESCE(SUM(ABS(amount_nanos::numeric)),0)+$2<=$3 FROM customer_balance_entries WHERE reverses_entry_id=$1")
            .bind(original).bind(amount_nanos).bind(limit).fetch_one(&mut *tx).await?;
        if !within_limit {
            return Err(StoreError::Conflict);
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO customer_balance_entries(id,organization_id,account_id,currency,kind,amount_nanos,idempotency_key,reverses_entry_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(id).bind(organization).bind(account).bind(currency).bind(kind).bind(signed).bind(idempotency_key).bind(original).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(id)
    }

    /// Bounded restart recovery; elapsed time never makes uncertain work free.
    pub async fn recover_customer_balance_releases(
        &self,
        after: Option<Uuid>,
    ) -> Result<(Option<Uuid>, usize), StoreError> {
        Ok(self
            .recover_financial_stage(
                crate::financial_recovery::FinancialStage::BalanceRelease,
                Some(after),
            )
            .await?
            .unwrap_or((after, 0)))
    }

    /// Trusted financial administration only; changing credit is not funding.
    pub async fn configure_customer_balance_policy(
        &self,
        organization: Uuid,
        currency: &str,
        credit_limit_nanos: i64,
        warning_threshold_nanos: Option<i64>,
        expected_revision: i64,
    ) -> Result<i64, StoreError> {
        self.configure_customer_balance_policy_recorded(
            organization,
            currency,
            credit_limit_nanos,
            false,
            warning_threshold_nanos,
            expected_revision,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn configure_customer_balance_policy_recorded(
        &self,
        organization: Uuid,
        currency: &str,
        credit_limit_nanos: i64,
        unlimited_credit: bool,
        warning_threshold_nanos: Option<i64>,
        expected_revision: i64,
        actor: Option<crate::OperatorAuditActor>,
    ) -> Result<i64, StoreError> {
        if currency.len() != 3
            || !currency.bytes().all(|b| b.is_ascii_uppercase())
            || credit_limit_nanos < 0
            || warning_threshold_nanos.is_some_and(|v| v < 0)
            || expected_revision < 0
            || expected_revision == i64::MAX
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        sqlx::query("INSERT INTO customer_balance_accounts(id,organization_id,currency) VALUES($1,$2,$3) ON CONFLICT(organization_id,currency) DO NOTHING")
            .bind(Uuid::new_v4()).bind(organization).bind(currency).execute(&mut *tx).await?;
        let (account, revision): (Uuid,i64)=sqlx::query_as("SELECT id,policy_revision FROM customer_balance_accounts WHERE organization_id=$1 AND currency=$2 FOR NO KEY UPDATE")
            .bind(organization).bind(currency).fetch_one(&mut *tx).await?;
        if revision != expected_revision {
            return Err(StoreError::Conflict);
        }
        let safe: bool = if unlimited_credit {
            true
        } else {
            sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM customer_balance_reservations WHERE account_id=$1 AND released_at IS NULL AND NOT niu_text_reservation_expired_or_cancelled(attempt_id, created_at, clock_timestamp())) OR COALESCE((SELECT posted_balance_nanos FROM customer_balance_accounts WHERE id=$1),0)+$2-niu_customer_account_outstanding($1)>=0")
                .bind(account)
                .bind(credit_limit_nanos)
                .fetch_one(&mut *tx)
                .await?
        };
        if !safe {
            return Err(StoreError::Unresolved);
        }
        let next = revision + 1;
        sqlx::query("INSERT INTO customer_balance_policy_revisions(organization_id,account_id,currency,revision,credit_limit_nanos,unlimited_credit,warning_threshold_nanos) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(organization).bind(account).bind(currency).bind(next).bind(credit_limit_nanos).bind(unlimited_credit).bind(warning_threshold_nanos).execute(&mut *tx).await?;
        sqlx::query("UPDATE customer_balance_accounts SET credit_limit_nanos=$2,unlimited_credit=$3,warning_threshold_nanos=$4,policy_revision=$5 WHERE id=$1")
            .bind(account).bind(credit_limit_nanos).bind(unlimited_credit).bind(warning_threshold_nanos).bind(next).execute(&mut *tx).await?;
        if let Some(actor) = actor {
            let (kind, operator) = actor.kind_and_id();
            sqlx::query("INSERT INTO customer_credit_policy_events(id,account_id,revision,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5)")
                .bind(Uuid::new_v4()).bind(account).bind(next).bind(kind).bind(operator)
                .execute(&mut *tx).await?;
        }
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_org_funding(organization);
        Ok(next)
    }

    /// Company preference write; never changes approved credit or ledger funds.
    pub async fn configure_customer_balance_warning(
        &self,
        organization: Uuid,
        currency: &str,
        threshold: Option<i64>,
        expected_revision: i64,
    ) -> Result<i64, StoreError> {
        if currency.len() != 3
            || !currency.bytes().all(|b| b.is_ascii_uppercase())
            || threshold.is_some_and(|v| v < 0)
            || !(0..i64::MAX).contains(&expected_revision)
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let (account,credit,unlimited_credit,revision):(Uuid,i64,bool,i64)=sqlx::query_as("SELECT id,credit_limit_nanos,unlimited_credit,policy_revision FROM customer_balance_accounts WHERE organization_id=$1 AND currency=$2 FOR NO KEY UPDATE").bind(organization).bind(currency).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        if revision != expected_revision {
            return Err(StoreError::Conflict);
        }
        let next = revision + 1;
        sqlx::query("INSERT INTO customer_balance_policy_revisions(organization_id,account_id,currency,revision,credit_limit_nanos,unlimited_credit,warning_threshold_nanos) VALUES($1,$2,$3,$4,$5,$6,$7)").bind(organization).bind(account).bind(currency).bind(next).bind(credit).bind(unlimited_credit).bind(threshold).execute(&mut *tx).await?;
        sqlx::query("UPDATE customer_balance_accounts SET warning_threshold_nanos=$2,policy_revision=$3 WHERE id=$1").bind(account).bind(threshold).bind(next).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(next)
    }

    pub async fn customer_balance_enabled(&self, organization: Uuid) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_balance_accounts WHERE organization_id=$1)",
        )
        .bind(organization)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Reserve a trusted, conservative customer-liability bound before dispatch.
    /// The gateway must derive this bound; client-submitted prices are invalid.
    pub async fn reserve_customer_balance(
        &self,
        scope: TenantScope,
        attempt: Uuid,
        maximum_nanos: i64,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        reserve_customer_balance_in_tx(&mut tx, scope, attempt, maximum_nanos).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Uncertain/disconnected requests retain their liability reservation.
    pub async fn release_nonexecuted_customer_balance(
        &self,
        scope: TenantScope,
        attempt: Uuid,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        Self::release_nonexecuted_customer_balance_in_tx(&mut tx, scope, attempt).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub(crate) async fn release_nonexecuted_customer_balance_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        attempt: Uuid,
    ) -> Result<(), StoreError> {
        if Self::release_customer_unit_nonexecuted_in_tx(tx, scope, attempt).await? {
            return Ok(());
        }
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
            .bind(scope.organization_id)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(StoreError::Conflict)?;

        sqlx::query("SELECT c.id FROM customer_balance_accounts c JOIN customer_attempt_balance_accounts b ON b.account_id=c.id WHERE b.attempt_id=$1 AND b.organization_id=$2 AND b.project_id=$3 FOR NO KEY UPDATE OF c")
            .bind(attempt).bind(scope.organization_id).bind(scope.project_id).fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
        let state: String = sqlx::query_scalar("SELECT execution FROM attempts WHERE id=$1 AND organization_id=$2 AND project_id=$3 FOR UPDATE")
            .bind(attempt).bind(scope.organization_id).bind(scope.project_id).fetch_one(&mut **tx).await?;
        let releasable = matches!(state.as_str(), "not_sent" | "confirmed_not_executed")
            || sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS( \
                     SELECT 1 FROM customer_balance_reservations r \
                     WHERE r.attempt_id=$1 \
                       AND niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp()) \
                 )",
            )
            .bind(attempt)
            .fetch_one(&mut **tx)
            .await?;
        if !releasable {
            return Err(StoreError::Unresolved);
        }
        sqlx::query("UPDATE customer_balance_reservations SET released_at=now() WHERE attempt_id=$1 AND released_at IS NULL")
            .bind(attempt).execute(&mut **tx).await?;
        Ok(())
    }

    /// Internal settlement boundary: caller must authenticate the funding source
    /// and verify settlement. Never expose this as an unverified customer top-up.
    pub async fn record_settled_customer_funding(
        &self,
        organization: Uuid,
        currency: &str,
        amount_nanos: i64,
        channel: &str,
        payment_reference: &str,
    ) -> Result<Uuid, StoreError> {
        if amount_nanos <= 0
            || currency.len() != 3
            || !currency.bytes().all(|b| b.is_ascii_uppercase())
            || channel.trim().is_empty()
            || channel.len() > 100
            || payment_reference.trim().is_empty()
            || payment_reference.len() > 200
            || channel
                .chars()
                .chain(payment_reference.chars())
                .any(char::is_control)
            || channel != channel.trim()
            || payment_reference != payment_reference.trim()
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_tx().await?;
        // Serialize account creation and same-company callback retries.
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let prior: Option<(Uuid, Uuid, String, i64)> = sqlx::query_as("SELECT entry_id,organization_id,currency,amount_nanos FROM customer_funding_receipts WHERE channel=$1 AND payment_reference=$2")
            .bind(channel).bind(payment_reference).fetch_optional(&mut *tx).await?;
        if let Some((entry, owner, saved_currency, saved_amount)) = prior {
            return if owner == organization
                && saved_currency == currency
                && saved_amount == amount_nanos
            {
                Ok(entry)
            } else {
                Err(StoreError::Conflict)
            };
        }
        sqlx::query("INSERT INTO customer_balance_accounts(id,organization_id,currency) VALUES($1,$2,$3) ON CONFLICT(organization_id,currency) DO NOTHING")
            .bind(Uuid::new_v4()).bind(organization).bind(currency).execute(&mut *tx).await?;
        let account: Uuid = sqlx::query_scalar("SELECT id FROM customer_balance_accounts WHERE organization_id=$1 AND currency=$2 FOR NO KEY UPDATE")
            .bind(organization).bind(currency).fetch_one(&mut *tx).await?;
        let entry = Uuid::new_v4();
        sqlx::query("INSERT INTO customer_balance_entries(id,organization_id,account_id,currency,kind,amount_nanos,idempotency_key) VALUES($1,$2,$3,$4,'funding',$5,$1)")
            .bind(entry).bind(organization).bind(account).bind(currency).bind(amount_nanos).execute(&mut *tx).await?;
        let inserted = sqlx::query("INSERT INTO customer_funding_receipts(channel,payment_reference,organization_id,account_id,currency,entry_id,amount_nanos) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
            .bind(channel).bind(payment_reference).bind(organization).bind(account).bind(currency).bind(entry).bind(amount_nanos).execute(&mut *tx).await?;
        if inserted.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        crate::commit_tx(tx).await?;
        Ok(entry)
    }

    /// Organization-level account data. Callers must authorize account access;
    /// workspace-only read permission is insufficient for a shared balance.
    /// Posted headroom excludes reservations and is not an admission guarantee.
    pub async fn customer_balance_summary(
        &self,
        organization: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        // One statement snapshot for every displayed amount. Calling a volatile
        // admission function twice could observe different concurrent commits.
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let balances: Vec<(Uuid, Value)> =
            sqlx::query_as(include_str!("customer_balance_projection.sql"))
                .bind(vec![organization])
                .fetch_all(&mut *snapshot)
                .await?;
        crate::commit_tx(snapshot).await?;
        Ok(balances.into_iter().map(|(_, balance)| balance).collect())
    }

    /// One shared company cursor contract for platform financial and pricing tools.
    pub(crate) async fn platform_company_page_in_tx(
        snapshot: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<(Vec<PlatformCompanyRecord>, Option<Uuid>), StoreError> {
        Self::platform_company_page_filtered_in_tx(snapshot, after, limit, None, None, None).await
    }

    pub(crate) async fn platform_company_page_filtered_in_tx(
        snapshot: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        after: Option<Uuid>,
        limit: i64,
        query: Option<&str>,
        account_kind: Option<&str>,
        funding_filter: Option<(bool, &str)>,
    ) -> Result<(Vec<PlatformCompanyRecord>, Option<Uuid>), StoreError> {
        if !(1..=100).contains(&limit) {
            return Err(StoreError::InvalidPrice);
        }
        if let Some(kind) = account_kind
            && !matches!(kind, "personal" | "organization")
        {
            return Err(StoreError::InvalidPrice);
        }
        let search_pattern = match query.map(str::trim).filter(|value| !value.is_empty()) {
            Some(trimmed) => {
                if trimmed.chars().count() > 120 {
                    return Err(StoreError::InvalidPrice);
                }
                let escaped = trimmed
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                Some(format!("%{escaped}%"))
            }
            None => None,
        };
        if let Some(cursor) = after {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM organizations WHERE id=$1)")
                    .bind(cursor)
                    .fetch_one(&mut **snapshot)
                    .await?;
            if !exists {
                return Err(StoreError::Conflict);
            }
        }
        let (funding_required, funding_currency) = match funding_filter {
            Some((has_funding, currency)) => (Some(has_funding), Some(currency)),
            None => (None, None),
        };
        let mut companies: Vec<PlatformCompanyRecord> = sqlx::query_as(
            "SELECT o.id, o.name, o.slug, o.account_kind, to_jsonb(o.created_at) #>> '{}' AS created_at \
             FROM organizations o \
             WHERE ($1::uuid IS NULL OR o.id > $1) \
               AND ($2::text IS NULL OR o.account_kind = $2) \
               AND ($3::text IS NULL \
                 OR o.name ILIKE $3 ESCAPE '\\' \
                 OR o.slug ILIKE $3 ESCAPE '\\' \
                 OR EXISTS ( \
                   SELECT 1 \
                   FROM admin_operators ao \
                   LEFT JOIN account_memberships am ON am.operator_id = ao.id \
                   LEFT JOIN member_password_credentials mpc ON mpc.operator_id = COALESCE(am.identity_id, ao.id) \
                   WHERE ao.organization_id = o.id \
                     AND ao.revoked_at IS NULL \
                     AND (ao.name ILIKE $3 ESCAPE '\\' OR mpc.email ILIKE $3 ESCAPE '\\') \
                 )) \
               AND ($5::boolean IS NULL OR ( \
                 EXISTS( \
                   SELECT 1 FROM customer_balance_accounts a \
                   WHERE a.organization_id = o.id \
                     AND a.currency = $6 \
                     AND ( \
                       a.unlimited_credit \
                       OR a.credit_limit_nanos > 0 \
                       OR EXISTS(SELECT 1 FROM customer_balance_entries e WHERE e.account_id = a.id AND e.kind = 'funding') \
                       OR EXISTS( \
                         SELECT 1 FROM customer_balance_grants g \
                         WHERE g.account_id = a.id \
                           AND NOT EXISTS(SELECT 1 FROM customer_balance_grant_corrections c WHERE c.grant_id = g.id) \
                       ) \
                     ) \
                 ) OR EXISTS( \
                   SELECT 1 \
                   FROM customer_unit_configuration c \
                   JOIN customer_unit_lots l ON l.organization_id = o.id \
                   WHERE c.singleton AND c.billing_mode = 'credits' \
                 ) \
               ) = $5) \
             ORDER BY o.id \
             LIMIT $4",
        )
        .bind(after)
        .bind(account_kind)
        .bind(search_pattern)
        .bind(limit + 1)
        .bind(funding_required)
        .bind(funding_currency)
        .fetch_all(&mut **snapshot)
        .await?;
        let more = companies.len() > limit as usize;
        companies.truncate(limit as usize);
        let next = if more {
            companies.last().map(|company| company.id)
        } else {
            None
        };
        Ok((companies, next))
    }

    /// Platform-only named account discovery; callers must authorize platform
    /// administration. Shared arithmetic, one bounded snapshot and no ledger detail.
    pub async fn platform_customer_accounts(
        &self,
        after: Option<Uuid>,
        limit: i64,
        query: Option<&str>,
        account_kind: Option<&str>,
        funding_filter: Option<(bool, &str)>,
    ) -> Result<Value, StoreError> {
        if !(1..=100).contains(&limit) {
            return Err(StoreError::InvalidPrice);
        }
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let (companies, next) = Self::platform_company_page_filtered_in_tx(
            &mut snapshot,
            after,
            limit,
            query,
            account_kind,
            funding_filter,
        )
        .await?;
        let ids: Vec<Uuid> = companies.iter().map(|company| company.id).collect();
        let balances: Vec<(Uuid, Value)> =
            sqlx::query_as(include_str!("customer_balance_projection.sql"))
                .bind(&ids)
                .fetch_all(&mut *snapshot)
                .await?;
        let mut grouped = std::collections::BTreeMap::<Uuid, Vec<Value>>::new();
        for (organization, balance) in balances {
            grouped.entry(organization).or_default().push(balance);
        }
        let credit_rows: Vec<(Uuid, String, i16, i64, bool)> =
            sqlx::query_as(include_str!("platform_customer_unit_summaries.sql"))
                .bind(&ids)
                .fetch_all(&mut *snapshot)
                .await?;
        let mut credits = std::collections::BTreeMap::<Uuid, Vec<(String, i16, i64, bool)>>::new();
        for (organization, name, display_precision, available_atoms, is_current) in credit_rows {
            credits.entry(organization).or_default().push((
                name,
                display_precision,
                available_atoms,
                is_current,
            ));
        }
        let workspace_count_rows: Vec<(Uuid, i64)> = sqlx::query_as(
            "SELECT organization_id, COUNT(*)::bigint FROM projects WHERE organization_id = ANY($1) GROUP BY organization_id",
        )
        .bind(&ids)
        .fetch_all(&mut *snapshot)
        .await?;
        let workspace_counts: std::collections::BTreeMap<Uuid, i64> =
            workspace_count_rows.into_iter().collect();

        let member_count_rows: Vec<(Uuid, i64)> = sqlx::query_as(
            "SELECT organization_id, COUNT(*)::bigint FROM admin_operators WHERE organization_id = ANY($1) AND revoked_at IS NULL GROUP BY organization_id",
        )
        .bind(&ids)
        .fetch_all(&mut *snapshot)
        .await?;
        let member_counts: std::collections::BTreeMap<Uuid, i64> =
            member_count_rows.into_iter().collect();

        let owner_rows: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
            "SELECT DISTINCT ON (o.organization_id) o.organization_id, o.name, c.email
             FROM admin_operators o
             LEFT JOIN account_memberships m ON m.operator_id = o.id
             LEFT JOIN member_password_credentials c ON c.operator_id = COALESCE(m.identity_id, o.id)
             WHERE o.organization_id = ANY($1)
               AND o.revoked_at IS NULL
               AND o.role = 'owner'
               AND o.project_id IS NULL
             ORDER BY o.organization_id, o.created_at ASC, o.id ASC",
        )
        .bind(&ids)
        .fetch_all(&mut *snapshot)
        .await?;
        let mut owners = std::collections::BTreeMap::<Uuid, Value>::new();
        for (org_id, name, email) in owner_rows {
            owners.insert(org_id, json!({ "name": name, "email": email }));
        }

        let custom_price_rows: Vec<(Uuid, i64)> = sqlx::query_as(
            "SELECT p.customer_organization_id, COUNT(DISTINCT p.head_id)::bigint
             FROM platform_retail_promotions p
             LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
             WHERE p.customer_organization_id = ANY($1)
               AND r.promotion_id IS NULL
               AND p.effective_from < p.effective_until
               AND floor(extract(epoch FROM clock_timestamp()))::bigint < p.effective_until
             GROUP BY p.customer_organization_id",
        )
        .bind(&ids)
        .fetch_all(&mut *snapshot)
        .await?;
        let custom_price_counts: std::collections::BTreeMap<Uuid, i64> =
            custom_price_rows.into_iter().collect();

        let data: Vec<Value> = companies
            .into_iter()
            .map(|company| {
                let credit_summary = credits
                    .remove(&company.id)
                    .map(|rows| platform_customer_credit_summary(&rows))
                    .unwrap_or(Value::Null);
                json!({
                    "organization_id": company.id,
                    "organization_name": company.name,
                    "account_kind": company.account_kind,
                    "slug": company.slug,
                    "created_at": company.created_at,
                    "owner": owners.remove(&company.id).unwrap_or(Value::Null),
                    "workspace_count": workspace_counts.get(&company.id).copied().unwrap_or(0),
                    "member_count": member_counts.get(&company.id).copied().unwrap_or(0),
                    "custom_price_count": custom_price_counts.get(&company.id).copied().unwrap_or(0),
                    "accounts": grouped.remove(&company.id).unwrap_or_default(),
                    "credits": credit_summary
                })
            })
            .collect();
        crate::commit_tx(snapshot).await?;
        Ok(json!({"data":data,"next_after":next}))
    }

    /// Single customer summary (balances, Credits, workspaces, members, pricing count,
    /// and recent billing activity) in one bounded snapshot.
    pub async fn platform_customer_account(
        &self,
        reference: impl ToString,
    ) -> Result<Option<Value>, StoreError> {
        let reference = reference.to_string();
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let org: Option<(Uuid, String, String, String, String)> = sqlx::query_as(
            "SELECT o.id, o.name, o.slug, o.account_kind, to_jsonb(o.created_at) #>> '{}' FROM organizations o
             WHERE o.id = $1 OR o.slug = $2 OR EXISTS (
                SELECT 1 FROM organization_slug_aliases a WHERE a.organization_id = o.id AND a.slug = $2
             ) ORDER BY (o.id = $1) DESC NULLS LAST LIMIT 1",
        )
        .bind(Uuid::parse_str(&reference).ok())
        .bind(&reference)
        .fetch_optional(&mut *snapshot)
        .await?;
        let Some((organization_id, organization_name, slug, account_kind, created_at)) = org else {
            crate::commit_tx(snapshot).await?;
            return Ok(None);
        };
        let ids = vec![organization_id];
        let balances: Vec<(Uuid, Value)> =
            sqlx::query_as(include_str!("customer_balance_projection.sql"))
                .bind(&ids)
                .fetch_all(&mut *snapshot)
                .await?;
        let accounts: Vec<Value> = balances.into_iter().map(|(_, balance)| balance).collect();
        let credit_rows: Vec<(Uuid, String, i16, i64, bool)> =
            sqlx::query_as(include_str!("platform_customer_unit_summaries.sql"))
                .bind(&ids)
                .fetch_all(&mut *snapshot)
                .await?;
        let credit_items: Vec<(String, i16, i64, bool)> = credit_rows
            .into_iter()
            .map(
                |(_, name, display_precision, available_atoms, is_current)| {
                    (name, display_precision, available_atoms, is_current)
                },
            )
            .collect();
        let credits = if credit_items.is_empty() {
            Value::Null
        } else {
            platform_customer_credit_summary(&credit_items)
        };
        let workspaces: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'id', p.id,
                'name', p.name,
                'slug', p.route_slug,
                'created_at', to_jsonb(p.created_at) #>> '{}'
             )
             FROM projects p
             WHERE p.organization_id = $1
             ORDER BY p.created_at ASC, p.id ASC",
        )
        .bind(organization_id)
        .fetch_all(&mut *snapshot)
        .await?;
        let members: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'id', o.id,
                'name', o.name,
                'email', c.email,
                'role', o.role,
                'project_id', o.project_id,
                'created_at', to_jsonb(o.created_at) #>> '{}'
             )
             FROM admin_operators o
             LEFT JOIN account_memberships m ON m.operator_id = o.id
             LEFT JOIN member_password_credentials c ON c.operator_id = COALESCE(m.identity_id, o.id)
             WHERE o.organization_id = $1 AND o.revoked_at IS NULL
             ORDER BY (CASE WHEN o.role = 'owner' AND o.project_id IS NULL THEN 0 ELSE 1 END), o.created_at ASC, o.id ASC",
        )
        .bind(organization_id)
        .fetch_all(&mut *snapshot)
        .await?;
        let owner = members
            .iter()
            .find(|m| m["role"] == "owner" && m["project_id"].is_null())
            .map(|m| json!({ "name": m["name"], "email": m["email"] }))
            .unwrap_or(Value::Null);
        let custom_price_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT p.head_id)::bigint
             FROM platform_retail_promotions p
             LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
             WHERE p.customer_organization_id = $1
               AND r.promotion_id IS NULL
               AND p.effective_from < p.effective_until
               AND floor(extract(epoch FROM clock_timestamp()))::bigint < p.effective_until",
        )
        .bind(organization_id)
        .fetch_one(&mut *snapshot)
        .await?;
        let recent_transactions: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'id', e.id,
                'kind', e.kind,
                'currency', e.currency,
                'amount_nanos', e.amount_nanos::text,
                'created_at', to_jsonb(e.created_at) #>> '{}',
                'reverses_entry_id', e.reverses_entry_id
             )
             FROM customer_balance_entries e
             WHERE e.organization_id = $1
             ORDER BY e.created_at DESC, e.id DESC
             LIMIT 25",
        )
        .bind(organization_id)
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;
        Ok(Some(json!({
            "organization_id": organization_id,
            "organization_name": organization_name,
            "account_kind": account_kind,
            "slug": slug,
            "created_at": created_at,
            "owner": owner,
            "workspace_count": workspaces.len(),
            "member_count": members.len(),
            "custom_price_count": custom_price_count,
            "workspaces": workspaces,
            "members": members,
            "recent_transactions": recent_transactions,
            "accounts": accounts,
            "credits": credits,
        })))
    }

    /// Current platform retail text rates for one alias, used to price shared routes
    /// in the configured platform currency (when configured).
    pub async fn platform_retail_text_pricing(
        &self,
        alias: &str,
    ) -> Result<Option<(String, i64, i64)>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT h.currency,(r.schedule->>'prompt_rate')::bigint,(r.schedule->>'completion_rate')::bigint \
             FROM platform_retail_price_heads h \
             JOIN platform_retail_standard_revisions r ON r.id=h.current_revision \
             WHERE h.model_alias=$1 \
               AND h.rate_kind='text' \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency=h.currency) \
               ) \
             ORDER BY h.id \
             LIMIT 1",
        )
        .bind(alias)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Standard published customer text schedules matching the active platform
    /// currency, stripped of internal revision and price identifiers.
    pub async fn public_standard_text_prices(
        &self,
    ) -> Result<std::collections::BTreeMap<String, Value>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let rows: Vec<(String, String, Value)> = sqlx::query_as(
            "SELECT h.model_alias, h.currency, r.schedule \
             FROM platform_retail_price_heads h \
             JOIN platform_currency c ON c.singleton AND c.currency = h.currency \
             JOIN platform_retail_standard_revisions r ON r.id = h.current_revision \
             WHERE h.rate_kind = 'text' AND h.current_revision IS NOT NULL \
             ORDER BY h.model_alias",
        )
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;
        let mut prices = std::collections::BTreeMap::new();
        for (alias, currency, raw_schedule) in rows {
            let schedule: crate::RetailSchedule =
                serde_json::from_value(raw_schedule).map_err(|_| StoreError::InvalidPrice)?;
            let crate::RetailSchedule::Text(text) = schedule else {
                return Err(StoreError::InvalidPrice);
            };
            let mut price = serde_json::to_value(text).map_err(|_| StoreError::InvalidPrice)?;
            price["currency"] = json!(currency);
            price["unit"] = json!("nanounits_per_million_tokens");
            price["pricing_source"] = json!("platform");
            prices.insert(alias, price);
        }
        Ok(prices)
    }

    /// Model aliases that have at least one published standard media selling
    /// price in the active platform currency.
    pub async fn public_standard_media_priced_models(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let aliases: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT h.model_alias \
             FROM platform_retail_price_heads h \
             JOIN platform_currency c ON c.singleton AND c.currency = h.currency \
             WHERE h.rate_kind = 'media' AND h.current_revision IS NOT NULL",
        )
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;
        Ok(aliases.into_iter().collect())
    }

    /// Model aliases that have a published media selling price applicable to
    /// the workspace (platform standard media price, explicit enrollment, or
    /// legacy workspace media price card).
    pub async fn workspace_media_priced_models(
        &self,
        scope: TenantScope,
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let aliases: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT model_alias FROM ( \
                 SELECT h.model_alias \
                 FROM platform_retail_price_heads h \
                 JOIN platform_currency c ON c.singleton AND c.currency = h.currency \
                 WHERE h.rate_kind = 'media' AND h.current_revision IS NOT NULL \
                 UNION \
                 SELECT h.model_alias \
                 FROM retail_media_enrollments e \
                 JOIN platform_retail_price_heads h ON h.id = e.price_id \
                 WHERE e.organization_id = $1 AND e.project_id = $2 \
                   AND e.price_id IS NOT NULL AND h.current_revision IS NOT NULL \
                 UNION \
                 SELECT c.model_alias \
                 FROM customer_media_rate_cards c \
                 LEFT JOIN customer_media_rate_retirements r \
                     ON r.organization_id = c.organization_id AND r.revision = c.revision \
                 WHERE c.organization_id = $1 \
                   AND COALESCE(r.effective_until, c.effective_until) IS NULL \
             ) priced",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;
        Ok(aliases.into_iter().collect())
    }

    /// Complete customer catalog prices; this compatibility map has no cursor.
    /// Never joins Provider offers or upstream costs.
    pub async fn customer_model_prices(
        &self,
        scope: TenantScope,
    ) -> Result<std::collections::BTreeMap<String, Value>, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let prices = Self::customer_model_prices_in_tx(&mut tx, scope).await?;
        crate::commit_tx(tx).await?;
        Ok(prices)
    }

    async fn customer_model_prices_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
    ) -> Result<std::collections::BTreeMap<String, Value>, StoreError> {
        let (exists, at): (bool, i64) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE organization_id=$1 AND id=$2), \
                    floor(extract(epoch FROM clock_timestamp()))::bigint",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut **tx)
        .await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        let rows: Vec<(String, Value)> = sqlx::query_as(
            "SELECT t.model_alias,jsonb_build_object('revision',r.id,'discount_baseline_revision',r.discount_baseline_revision,'currency',r.currency,'unit','nanounits_per_million_tokens','prompt_rate',r.prompt_rate::text,'completion_rate',r.completion_rate::text,'cached_prompt_rate',r.cached_prompt_rate::text,'reasoning_completion_rate',r.reasoning_completion_rate::text,'cache_write_prompt_rate',r.cache_write_prompt_rate::text,'context_tiers',r.context_tiers,'minimum_charge_nanos',r.minimum_charge_nanos::text,'request_fee_nanos',r.request_fee_nanos::text,'pricing_source','workspace') \
             FROM customer_tariffs t \
             JOIN customer_tariff_revisions r ON r.id=t.current_revision \
             WHERE t.organization_id=$1 AND t.project_id=$2 \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency) \
               ) \
               AND NOT EXISTS( \
                 SELECT 1 FROM retail_text_enrollments enrollment \
                 JOIN platform_retail_price_heads eh ON eh.id = enrollment.price_id \
                 WHERE enrollment.organization_id=t.organization_id \
                   AND enrollment.project_id=t.project_id \
                   AND enrollment.model_alias=t.model_alias \
                   AND enrollment.price_id IS NOT NULL \
                   AND ( \
                     NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                     OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = eh.currency) \
                   ) \
               ) \
             ORDER BY t.model_alias",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&mut **tx)
        .await?;
        let mut prices: std::collections::BTreeMap<String, Value> = rows.into_iter().collect();
        let enrollments: Vec<(String, Uuid)> = sqlx::query_as(
            "SELECT e.model_alias, e.price_id \
             FROM retail_text_enrollments e \
             JOIN platform_retail_price_heads h ON h.id = e.price_id \
             WHERE e.organization_id=$1 AND e.project_id=$2 AND e.price_id IS NOT NULL \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = h.currency) \
               ) \
             UNION ALL \
             SELECT h.model_alias, h.id AS price_id \
             FROM platform_retail_price_heads h \
             JOIN platform_currency c ON c.singleton AND c.currency=h.currency \
             WHERE h.rate_kind='text' AND h.current_revision IS NOT NULL \
               AND NOT EXISTS( \
                 SELECT 1 FROM retail_text_enrollments e \
                 LEFT JOIN platform_retail_price_heads eh ON eh.id = e.price_id \
                 WHERE e.organization_id=$1 AND e.project_id=$2 AND e.model_alias=h.model_alias \
                   AND (e.price_id IS NULL OR eh.currency = c.currency) \
               ) \
             ORDER BY price_id",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&mut **tx)
        .await?;
        if !enrollments.is_empty() {
            let head_ids: Vec<Uuid> = enrollments.iter().map(|(_, head)| *head).collect();
            let selected_by_head =
                Self::select_retail_prices_in_tx(tx, &head_ids, scope.organization_id, at).await?;
            for (alias, head) in enrollments {
                let selected = selected_by_head.get(&head).ok_or(StoreError::Conflict)?;
                let crate::RetailSchedule::Text(schedule) = &selected.schedule else {
                    return Err(StoreError::InvalidPrice);
                };
                let mut price =
                    serde_json::to_value(schedule).map_err(|_| StoreError::InvalidPrice)?;
                price["revision"] = json!(
                    selected
                        .promotion_revision
                        .unwrap_or(selected.baseline_revision)
                );
                price["discount_baseline_revision"] = json!(
                    selected
                        .promotion_revision
                        .map(|_| selected.baseline_revision)
                );
                price["currency"] = json!(selected.currency);
                price["unit"] = json!("nanounits_per_million_tokens");
                price["pricing_source"] = json!("platform");
                price["price_id"] = json!(selected.price_id);
                price["standard_revision"] = json!(selected.baseline_revision);
                price["promotion_revision"] = json!(selected.promotion_revision);
                price["promotion_scope"] = json!(selected.promotion_scope);
                price["selected_at"] = json!(selected.selected_at);
                price["price_version"] = json!(selected.version);
                prices.insert(alias, price);
            }
        }
        Ok(prices)
    }

    pub async fn publish_customer_tariff(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_with_cache(scope, input, None)
            .await
    }

    /// Missing cache-rate input cannot silently reset an existing cached tariff.
    pub async fn publish_customer_tariff_with_cache(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_with_minimum(scope, input, cached_prompt_rate, None)
            .await
    }

    /// The minimum is a retail currency amount, not a per-million-token rate.
    pub async fn publish_customer_tariff_with_minimum(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
        minimum_charge_nanos: Option<&str>,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_with_fixed(
            scope,
            input,
            cached_prompt_rate,
            minimum_charge_nanos,
            None,
        )
        .await
    }

    /// Fixed fees and floors are pinned retail amounts, independent of Provider rates.
    pub async fn publish_customer_tariff_with_fixed(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
        minimum_charge_nanos: Option<&str>,
        request_fee_nanos: Option<&str>,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_with_categories(
            scope,
            input,
            cached_prompt_rate,
            None,
            minimum_charge_nanos,
            request_fee_nanos,
        )
        .await
    }

    pub async fn publish_customer_tariff_with_categories(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
        reasoning_completion_rate: Option<Option<&str>>,
        minimum_charge_nanos: Option<&str>,
        request_fee_nanos: Option<&str>,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_schedule(
            scope,
            input,
            CustomerCategoryRates {
                cached_prompt: cached_prompt_rate,
                reasoning_completion: reasoning_completion_rate,
                cache_write_prompt: None,
            },
            minimum_charge_nanos,
            request_fee_nanos,
            None,
        )
        .await
    }

    pub async fn publish_customer_tariff_schedule(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        categories: CustomerCategoryRates<'_>,
        minimum_charge_nanos: Option<&str>,
        request_fee_nanos: Option<&str>,
        context_tiers: Option<&[crate::ContextPriceTier]>,
    ) -> Result<Uuid, StoreError> {
        self.publish_customer_tariff_revision(
            scope,
            input,
            CustomerTariffPublication {
                categories,
                minimum_charge_nanos,
                request_fee_nanos,
                context_tiers,
                discount_baseline_revision: None,
            },
        )
        .await
    }

    /// Atomically publish explicit rates and their original-price provenance.
    /// Baselines are immutable; existing operation bindings never change.
    pub async fn publish_customer_tariff_revision(
        &self,
        scope: TenantScope,
        input: &ProviderOfferInput,
        publication: CustomerTariffPublication<'_>,
    ) -> Result<Uuid, StoreError> {
        let CustomerTariffPublication {
            categories,
            minimum_charge_nanos,
            request_fee_nanos,
            context_tiers,
            discount_baseline_revision,
        } = publication;
        let mut tiers = context_tiers.unwrap_or_default().to_vec();
        crate::normalize_context_tiers(&mut tiers)?;
        let tiers_json = serde_json::to_value(&tiers).map_err(|_| StoreError::InvalidPrice)?;
        let CustomerCategoryRates {
            cached_prompt: cached_prompt_rate,
            cache_write_prompt: cache_write_prompt_rate,
            reasoning_completion: reasoning_completion_rate,
        } = categories;
        let written = cache_write_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let reasoning = reasoning_completion_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let request_fee = match request_fee_nanos {
            Some(value) if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                value.parse::<i64>().map_err(|_| StoreError::InvalidPrice)?
            }
            Some(_) => return Err(StoreError::InvalidPrice),
            None => 0,
        };
        let minimum = match minimum_charge_nanos {
            Some(value) if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                value.parse::<i64>().map_err(|_| StoreError::InvalidPrice)?
            }
            Some(_) => return Err(StoreError::InvalidPrice),
            None => 0,
        };
        let cached = cached_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let prompt = crate::pricing::parse_token_rate(&input.prompt_rate)?;
        let completion = crate::pricing::parse_token_rate(&input.completion_rate)?;
        if input.currency.len() != 3
            || !input.currency.bytes().all(|b| b.is_ascii_uppercase())
            || input.model_alias.trim().is_empty()
            || input.model_alias.len() > 200
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_tx().await?;
        sqlx::query("SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR UPDATE")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        if Self::retail_text_price_in_tx(&mut tx, scope, &input.model_alias)
            .await?
            .is_some()
        {
            return Err(StoreError::Conflict);
        }
        #[derive(sqlx::FromRow)]
        struct CurrentTariff {
            id: Uuid,
            current_revision: Option<Uuid>,
            cached_prompt_rate: Option<i64>,
            minimum_charge_nanos: i64,
            request_fee_nanos: i64,
            reasoning_completion_rate: Option<i64>,
            cache_write_prompt_rate: Option<i64>,
            context_tiers: Value,
        }
        let existing: Option<CurrentTariff> =sqlx::query_as("SELECT t.id,t.current_revision,r.cached_prompt_rate,COALESCE(r.minimum_charge_nanos,0) AS minimum_charge_nanos,COALESCE(r.request_fee_nanos,0) AS request_fee_nanos,r.reasoning_completion_rate,r.cache_write_prompt_rate,COALESCE(r.context_tiers,'[]'::jsonb) AS context_tiers FROM customer_tariffs t LEFT JOIN customer_tariff_revisions r ON r.id=t.current_revision WHERE t.organization_id=$1 AND t.project_id=$2 AND t.model_alias=$3 FOR UPDATE OF t").bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias).fetch_optional(&mut *tx).await?;
        let tariff = match existing {
            Some(CurrentTariff {
                id,
                current_revision: revision,
                cached_prompt_rate: prior_cached,
                minimum_charge_nanos: prior_minimum,
                request_fee_nanos: prior_fee,
                reasoning_completion_rate: prior_reasoning,
                cache_write_prompt_rate: prior_written,
                context_tiers: prior_tiers,
            }) => {
                if (prior_tiers != json!([]) && context_tiers.is_none())
                    || (prior_written.is_some() && cache_write_prompt_rate.is_none())
                    || (prior_reasoning.is_some() && reasoning_completion_rate.is_none())
                    || (prior_cached.is_some() && cached_prompt_rate.is_none())
                    || (prior_minimum != 0 && minimum_charge_nanos.is_none())
                    || (prior_fee != 0 && request_fee_nanos.is_none())
                    || input.expected_revision != revision
                {
                    return Err(StoreError::Conflict);
                }
                id
            }
            None => {
                if input.expected_revision.is_some() {
                    return Err(StoreError::Conflict);
                }
                let id = Uuid::new_v4();
                sqlx::query("INSERT INTO customer_tariffs(id,organization_id,project_id,model_alias) VALUES($1,$2,$3,$4)").bind(id).bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias).execute(&mut *tx).await?;
                id
            }
        };
        if let Some(baseline) = discount_baseline_revision {
            let document = json!({"prompt_rate":prompt,"completion_rate":completion,
                "cached_prompt_rate":cached,"cache_write_prompt_rate":written,
                "reasoning_completion_rate":reasoning,"minimum_charge_nanos":minimum,
                "request_fee_nanos":request_fee,"context_tiers":tiers_json});
            let valid: bool = sqlx::query_scalar("SELECT niu_customer_discount_valid($1,$2,$3,$4)")
                .bind(baseline)
                .bind(&input.model_alias)
                .bind(&input.currency)
                .bind(document)
                .fetch_one(&mut *tx)
                .await?;
            if !valid {
                return Err(StoreError::Conflict);
            }
        }
        let revision = Uuid::new_v4();
        sqlx::query("INSERT INTO customer_tariff_revisions(id,tariff_id,currency,prompt_rate,completion_rate,cached_prompt_rate,minimum_charge_nanos,request_fee_nanos,reasoning_completion_rate,cache_write_prompt_rate,context_tiers,discount_baseline_revision) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)").bind(revision).bind(tariff).bind(&input.currency).bind(prompt).bind(completion).bind(cached).bind(minimum).bind(request_fee).bind(reasoning).bind(written).bind(tiers_json).bind(discount_baseline_revision).execute(&mut *tx).await?;
        sqlx::query("UPDATE customer_tariffs SET current_revision=$2 WHERE id=$1")
            .bind(tariff)
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO customer_billing_audit(organization_id,project_id,action,resource_id) VALUES($1,$2,'tariff_published',$3)").bind(scope.organization_id).bind(scope.project_id).bind(revision).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(revision)
    }
    pub async fn bind_customer_tariff(
        &self,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        Self::bind_customer_tariff_in_tx(&mut tx, scope, attempt, alias).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub(crate) async fn bind_customer_tariff_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
    ) -> Result<(), StoreError> {
        let mode: String = sqlx::query_scalar(
            "SELECT billing_mode FROM customer_unit_configuration WHERE singleton FOR SHARE",
        )
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query("SELECT o.id FROM operations o JOIN attempts a ON a.operation_id=o.id WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 AND a.resource_id=$4 AND a.execution='not_sent' AND o.organization_id=a.organization_id AND o.project_id=a.project_id AND o.model_alias=$4 FOR UPDATE OF o")
            .bind(attempt).bind(scope.organization_id).bind(scope.project_id).bind(alias)
            .fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
        sqlx::query("SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR SHARE")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        Self::bind_customer_tariff_prelocked_in_tx(tx, scope, attempt, alias, &mode, None, true)
            .await
    }

    /// Streamlined tariff binding for callers that already hold SHARE locks on
    /// `customer_unit_configuration`, `organizations`, and `projects`.
    /// When `new_operation_id` is `Some(op)`, `operations(op)` was just inserted
    /// in this transaction (already exclusively locked and cannot have legacy
    /// `customer_operation_tariffs` or `customer_unit_operation_tariffs`).
    pub(crate) async fn bind_customer_tariff_prelocked_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
        mode: &str,
        new_operation_id: Option<Uuid>,
        check_pool_candidate: bool,
    ) -> Result<(), StoreError> {
        let candidate_alias: Option<String> = if check_pool_candidate {
            sqlx::query_scalar(
                "SELECT m.model_alias FROM managed_attempt_routes m \
                 JOIN model_route_pools p ON p.alias = m.pool_alias \
                 WHERE m.attempt_id = $1 AND p.alias = $2 AND p.billing_mode = 'candidate_tariff'",
            )
            .bind(attempt)
            .bind(alias)
            .fetch_optional(&mut **tx)
            .await?
        } else {
            None
        };
        let tariff_alias = candidate_alias.as_deref().unwrap_or(alias);
        if mode == "credits" {
            return Self::bind_customer_unit_text_in_tx(tx, scope, attempt, tariff_alias).await;
        }
        if new_operation_id.is_none() {
            let unit_operation: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_unit_operation_tariffs t JOIN attempts a ON a.operation_id=t.operation_id WHERE a.id=$1)")
                .bind(attempt).fetch_one(&mut **tx).await?;
            if unit_operation {
                return Err(StoreError::Conflict);
            }
        }
        let (matched_platform, bound_balance) = Self::bind_platform_retail_text_with_hint_in_tx(
            tx,
            scope,
            attempt,
            alias,
            tariff_alias,
            new_operation_id,
        )
        .await?;
        if !matched_platform {
            sqlx::query(
                "INSERT INTO customer_attempt_tariffs(attempt_id,revision_id) \
                 SELECT a.id, COALESCE(pinned.revision_id, t.current_revision) \
                 FROM attempts a \
                 JOIN customer_tariffs t ON t.organization_id=a.organization_id AND t.project_id=a.project_id AND t.model_alias=$5 \
                 LEFT JOIN customer_operation_tariffs pinned ON pinned.operation_id=a.operation_id \
                 JOIN customer_tariff_revisions r ON r.id = COALESCE(pinned.revision_id, t.current_revision) \
                 WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 AND a.resource_id=$4 AND a.execution='not_sent' \
                   AND ( \
                     pinned.revision_id IS NOT NULL \
                     OR NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                     OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency) \
                   )",
            )
            .bind(attempt)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(alias)
            .bind(tariff_alias)
            .execute(&mut **tx)
            .await?;
        }
        if !bound_balance {
            sqlx::query("INSERT INTO customer_attempt_balance_accounts(attempt_id,organization_id,project_id,account_id,currency) SELECT a.id,a.organization_id,a.project_id,c.id,c.currency FROM attempts a JOIN customer_attempt_tariffs b ON b.attempt_id=a.id JOIN customer_tariff_revisions r ON r.id=b.revision_id JOIN customer_balance_accounts c ON c.organization_id=a.organization_id AND c.currency=r.currency WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 AND a.execution='not_sent' ON CONFLICT(attempt_id) DO NOTHING")
                .bind(attempt).bind(scope.organization_id).bind(scope.project_id).execute(&mut **tx).await?;
        }
        Ok(())
    }
}

/// Authoritative settled customer charge for one completed attempt.
/// Never contains Provider purchase rates, supplier expenses, or platform margins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettledCustomerCharge {
    pub currency: String,
    pub amount_nanos: i64,
}

/// One customer-visible billing component derived strictly from the attempt's
/// immutable customer tariff revision and provider-reported token counts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CustomerChargeLine {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_per_million_nanos: Option<String>,
    pub amount_nanos: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens_included_at_same_rate: Option<String>,
}

/// Authoritative customer-facing settlement breakdown for one settled attempt.
/// Strictly derived from the immutable customer tariff revision and ledger
/// settlement; never exposes upstream supplier prices or procurement terms.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CustomerChargeBreakdown {
    pub currency: String,
    pub total_nanos: String,
    pub lines: Vec<CustomerChargeLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_prompt_tokens_included_in_input: Option<String>,
    pub cached_prompt_rate_separate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tier_minimum_input_tokens: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_fee_nanos: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_charge_nanos: Option<String>,
}

/// Customer tariff pinned to an attempt at admission time. Used to compute the
/// exact customer-billed charge on streaming usage frames without exposing any
/// supplier pricing.
#[derive(Clone, Debug)]
pub struct AttemptCustomerTariff {
    pub currency: String,
    pub prompt_rate: i64,
    pub completion_rate: i64,
    pub cached_prompt_rate: Option<i64>,
    pub reasoning_completion_rate: Option<i64>,
    pub cache_write_prompt_rate: Option<i64>,
    pub context_tiers: Vec<crate::ContextPriceTier>,
    pub minimum_charge_nanos: i64,
    pub request_fee_nanos: i64,
}

impl AttemptCustomerTariff {
    /// Compute the exact customer charge in currency nanounits (or unit atoms)
    /// using the identical tier, category, and fixed-fee rules as PostgreSQL
    /// settlement (`accrue_customer_charge_in_tx`). Returns `None` if any
    /// required category count is missing or overflows.
    pub fn compute_charge_nanos(
        &self,
        prompt: u64,
        completion: u64,
        categories: Option<crate::RequestTokenCategories>,
    ) -> Option<i64> {
        let prompt = i64::try_from(prompt).ok()?;
        let completion = i64::try_from(completion).ok()?;
        let selected = crate::select_context_tier(&self.context_tiers, prompt).ok()?;
        let rates = selected.map_or(
            TokenRates {
                prompt: self.prompt_rate,
                completion: self.completion_rate,
            },
            |tier| tier.ordinary,
        );
        let cached = match selected.map_or(self.cached_prompt_rate, |tier| tier.cached_prompt) {
            Some(rate) => Some((categories?.cached_input_tokens?, rate)),
            None => None,
        };
        let reasoning = match selected.map_or(self.reasoning_completion_rate, |tier| {
            tier.reasoning_completion
        }) {
            Some(rate) => Some((categories?.reasoning_output_tokens?, rate)),
            None => None,
        };
        let written =
            match selected.map_or(self.cache_write_prompt_rate, |tier| tier.cache_write_prompt) {
                Some(rate) => Some((categories?.cache_write_input_tokens?, rate)),
                None => None,
            };
        let variable = rates
            .charge_with_cache_write(prompt, completion, cached, written, reasoning)
            .ok()?;
        crate::pricing::customer_charge_with_fixed(
            variable,
            self.request_fee_nanos,
            self.minimum_charge_nanos,
        )
        .ok()
    }

    /// Derive exact disjoint customer billing lines from the pinned immutable
    /// tariff revision and provider-reported tokens, reconciled to `settled_total_nanos`.
    pub fn compute_breakdown(
        &self,
        prompt: i64,
        completion: i64,
        categories: Option<crate::RequestTokenCategories>,
        settled_total_nanos: i64,
    ) -> Option<CustomerChargeBreakdown> {
        if prompt < 0 || completion < 0 {
            return None;
        }
        let selected = crate::select_context_tier(&self.context_tiers, prompt).ok()?;
        let rates = selected.map_or(
            TokenRates {
                prompt: self.prompt_rate,
                completion: self.completion_rate,
            },
            |tier| tier.ordinary,
        );
        let effective_cached_rate =
            selected.map_or(self.cached_prompt_rate, |tier| tier.cached_prompt);
        let effective_write_rate =
            selected.map_or(self.cache_write_prompt_rate, |tier| tier.cache_write_prompt);
        let effective_reasoning_rate = selected.map_or(self.reasoning_completion_rate, |tier| {
            tier.reasoning_completion
        });

        let reported_cached = categories
            .and_then(|c| c.cached_input_tokens)
            .filter(|&n| n >= 0);
        let reported_written = categories
            .and_then(|c| c.cache_write_input_tokens)
            .filter(|&n| n >= 0);
        let reported_reasoning = categories
            .and_then(|c| c.reasoning_output_tokens)
            .filter(|&n| n >= 0);

        let cached_sep = match effective_cached_rate {
            Some(rate) => Some((reported_cached?, rate)),
            None => None,
        };
        let written_sep = match effective_write_rate {
            Some(rate) => Some((reported_written?, rate)),
            None => None,
        };
        let reasoning_sep = match effective_reasoning_rate {
            Some(rate) => Some((reported_reasoning?, rate)),
            None => None,
        };

        let cached_tokens_sep = cached_sep.map_or(0, |(t, _)| t);
        let written_tokens_sep = written_sep.map_or(0, |(t, _)| t);
        let reasoning_tokens_sep = reasoning_sep.map_or(0, |(t, _)| t);
        let ordinary_input_tokens = prompt
            .checked_sub(cached_tokens_sep)?
            .checked_sub(written_tokens_sep)?;
        let ordinary_output_tokens = completion.checked_sub(reasoning_tokens_sep)?;
        if ordinary_input_tokens < 0 || ordinary_output_tokens < 0 {
            return None;
        }

        let cached_prompt_rate_separate = effective_cached_rate.is_some();
        let cached_included_at_same_rate = if !cached_prompt_rate_separate {
            reported_cached.filter(|&n| n > 0 && n <= ordinary_input_tokens)
        } else {
            None
        };

        struct RawLine {
            kind: &'static str,
            tokens: i64,
            rate: i64,
            exact: i128,
            cached_included: Option<i64>,
        }

        let mut raw_lines = Vec::new();
        // Always include ordinary input when tokens > 0 or no separate input categories exist.
        if ordinary_input_tokens > 0 || (cached_tokens_sep == 0 && written_tokens_sep == 0) {
            raw_lines.push(RawLine {
                kind: "input",
                tokens: ordinary_input_tokens,
                rate: rates.prompt,
                exact: i128::from(ordinary_input_tokens) * i128::from(rates.prompt),
                cached_included: cached_included_at_same_rate,
            });
        }
        if let Some((tokens, rate)) = cached_sep
            && tokens > 0
        {
            raw_lines.push(RawLine {
                kind: "cached_input",
                tokens,
                rate,
                exact: i128::from(tokens) * i128::from(rate),
                cached_included: None,
            });
        }
        if let Some((tokens, rate)) = written_sep
            && tokens > 0
        {
            raw_lines.push(RawLine {
                kind: "cache_write_input",
                tokens,
                rate,
                exact: i128::from(tokens) * i128::from(rate),
                cached_included: None,
            });
        }
        if ordinary_output_tokens > 0 || reasoning_tokens_sep == 0 {
            raw_lines.push(RawLine {
                kind: "output",
                tokens: ordinary_output_tokens,
                rate: rates.completion,
                exact: i128::from(ordinary_output_tokens) * i128::from(rates.completion),
                cached_included: None,
            });
        }
        if let Some((tokens, rate)) = reasoning_sep
            && tokens > 0
        {
            raw_lines.push(RawLine {
                kind: "reasoning_output",
                tokens,
                rate,
                exact: i128::from(tokens) * i128::from(rate),
                cached_included: None,
            });
        }

        let total_exact: i128 = raw_lines.iter().map(|line| line.exact).sum();
        let token_charge = i64::try_from((total_exact + 999_999) / 1_000_000).ok()?;
        let mut line_nanos: Vec<i64> = raw_lines
            .iter()
            .map(|line| i64::try_from(line.exact / 1_000_000).ok())
            .collect::<Option<Vec<_>>>()?;
        let floor_sum: i64 = line_nanos.iter().copied().sum();
        let mut remainder_nanos = token_charge.saturating_sub(floor_sum);
        if remainder_nanos > 0 {
            let mut order: Vec<usize> = (0..raw_lines.len()).collect();
            order.sort_by(|&a, &b| {
                (raw_lines[b].exact % 1_000_000)
                    .cmp(&(raw_lines[a].exact % 1_000_000))
                    .then_with(|| a.cmp(&b))
            });
            for idx in order {
                if remainder_nanos == 0 {
                    break;
                }
                if raw_lines[idx].exact % 1_000_000 > 0 {
                    line_nanos[idx] = line_nanos[idx].checked_add(1)?;
                    remainder_nanos -= 1;
                }
            }
        }

        let mut lines: Vec<CustomerChargeLine> = raw_lines
            .into_iter()
            .zip(line_nanos)
            .map(|(raw, amount)| CustomerChargeLine {
                kind: raw.kind.to_owned(),
                tokens: Some(raw.tokens.to_string()),
                rate_per_million_nanos: Some(raw.rate.to_string()),
                amount_nanos: amount.to_string(),
                cached_tokens_included_at_same_rate: raw.cached_included.map(|n| n.to_string()),
            })
            .collect();

        if self.request_fee_nanos > 0 {
            lines.push(CustomerChargeLine {
                kind: "request_fee".to_owned(),
                tokens: None,
                rate_per_million_nanos: None,
                amount_nanos: self.request_fee_nanos.to_string(),
                cached_tokens_included_at_same_rate: None,
            });
        }
        let subtotal_with_fee = token_charge.checked_add(self.request_fee_nanos)?;
        let computed_total = subtotal_with_fee.max(self.minimum_charge_nanos);
        if self.minimum_charge_nanos > subtotal_with_fee {
            lines.push(CustomerChargeLine {
                kind: "minimum_adjustment".to_owned(),
                tokens: None,
                rate_per_million_nanos: None,
                amount_nanos: (self.minimum_charge_nanos - subtotal_with_fee).to_string(),
                cached_tokens_included_at_same_rate: None,
            });
        }
        if settled_total_nanos != computed_total {
            lines.push(CustomerChargeLine {
                kind: "adjustment".to_owned(),
                tokens: None,
                rate_per_million_nanos: None,
                amount_nanos: (settled_total_nanos - computed_total).to_string(),
                cached_tokens_included_at_same_rate: None,
            });
        }

        Some(CustomerChargeBreakdown {
            currency: self.currency.clone(),
            total_nanos: settled_total_nanos.to_string(),
            lines,
            cached_prompt_tokens_included_in_input: cached_included_at_same_rate
                .map(|n| n.to_string()),
            cached_prompt_rate_separate,
            context_tier_minimum_input_tokens: selected.map(|t| t.minimum_input_tokens.to_string()),
            request_fee_nanos: (self.request_fee_nanos > 0)
                .then(|| self.request_fee_nanos.to_string()),
            minimum_charge_nanos: (self.minimum_charge_nanos > 0)
                .then(|| self.minimum_charge_nanos.to_string()),
        })
    }
}

impl Store {
    /// Read the settled customer charge for a completed attempt. Checks currency
    /// activity charges first and falls back to credits unit charges.
    pub async fn settled_customer_charge(
        &self,
        scope: TenantScope,
        attempt: Uuid,
    ) -> Result<Option<SettledCustomerCharge>, StoreError> {
        if let Some((currency, amount_nanos)) = sqlx::query_as::<_, (String, i64)>(
            "SELECT currency, amount_nanos \
             FROM customer_activity_charges \
             WHERE organization_id=$1 AND project_id=$2 AND attempt_id=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(attempt)
        .fetch_optional(&self.pool)
        .await?
        {
            return Ok(Some(SettledCustomerCharge {
                currency,
                amount_nanos,
            }));
        }
        if let Some((unit_name, net_atoms)) = sqlx::query_as::<_, (String, i64)>(
            "SELECT unit_name, net_atoms \
             FROM customer_activity_unit_charges \
             WHERE organization_id=$1 AND project_id=$2 AND attempt_id=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(attempt)
        .fetch_optional(&self.pool)
        .await?
        {
            return Ok(Some(SettledCustomerCharge {
                currency: unit_name,
                amount_nanos: net_atoms,
            }));
        }
        Ok(None)
    }

    /// Read the customer text tariff pinned to `attempt` at admission time.
    /// Supports both currency tariffs and credits unit text tariffs.
    pub async fn attempt_customer_tariff(
        &self,
        attempt: Uuid,
    ) -> Result<Option<AttemptCustomerTariff>, StoreError> {
        let row = sqlx::query(
            "SELECT r.currency, r.prompt_rate, r.completion_rate, r.cached_prompt_rate, \
                    r.reasoning_completion_rate, r.cache_write_prompt_rate, r.context_tiers, \
                    r.minimum_charge_nanos, r.request_fee_nanos \
             FROM customer_attempt_tariffs b \
             JOIN customer_tariff_revisions r ON r.id=b.revision_id \
             WHERE b.attempt_id=$1",
        )
        .bind(attempt)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(row) = row {
            let context_tiers: Vec<crate::ContextPriceTier> =
                serde_json::from_value(row.get("context_tiers"))
                    .map_err(|_| StoreError::InvalidPrice)?;
            return Ok(Some(AttemptCustomerTariff {
                currency: row.get("currency"),
                prompt_rate: row.get("prompt_rate"),
                completion_rate: row.get("completion_rate"),
                cached_prompt_rate: row.get("cached_prompt_rate"),
                reasoning_completion_rate: row.get("reasoning_completion_rate"),
                cache_write_prompt_rate: row.get("cache_write_prompt_rate"),
                context_tiers,
                minimum_charge_nanos: row.get("minimum_charge_nanos"),
                request_fee_nanos: row.get("request_fee_nanos"),
            }));
        }
        let unit_row = sqlx::query(
            "SELECT d.name AS unit_name, t.price \
             FROM customer_unit_attempt_tariffs b \
             JOIN customer_unit_text_tariffs t ON t.revision=b.revision \
             JOIN customer_unit_definitions d ON d.revision=t.definition_revision \
             WHERE b.attempt_id=$1",
        )
        .bind(attempt)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(row) = unit_row {
            let unit_name: String = row.get("unit_name");
            let price: crate::CustomerUnitTextPrice =
                serde_json::from_value(row.get("price")).map_err(|_| StoreError::InvalidPrice)?;
            let prompt_rate = crate::pricing::parse_token_rate(&price.prompt_rate)?;
            let completion_rate = crate::pricing::parse_token_rate(&price.completion_rate)?;
            let cached_prompt_rate = price
                .cached_prompt_rate
                .as_deref()
                .map(crate::pricing::parse_token_rate)
                .transpose()?;
            let reasoning_completion_rate = price
                .reasoning_completion_rate
                .as_deref()
                .map(crate::pricing::parse_token_rate)
                .transpose()?;
            let cache_write_prompt_rate = price
                .cache_write_prompt_rate
                .as_deref()
                .map(crate::pricing::parse_token_rate)
                .transpose()?;
            let minimum_charge_nanos =
                crate::pricing::parse_token_rate(&price.minimum_charge_atoms)?;
            let request_fee_nanos = crate::pricing::parse_token_rate(&price.request_fee_atoms)?;
            return Ok(Some(AttemptCustomerTariff {
                currency: unit_name,
                prompt_rate,
                completion_rate,
                cached_prompt_rate,
                reasoning_completion_rate,
                cache_write_prompt_rate,
                context_tiers: price.context_tiers,
                minimum_charge_nanos,
                request_fee_nanos,
            }));
        }
        Ok(None)
    }

    /// Batch-compute exact customer-only settlement breakdowns for settled text
    /// attempts from their immutable pinned tariff revision and ledger charge.
    /// Never reads upstream Provider offers, costs, or procurement terms.
    pub(crate) async fn load_customer_charge_breakdowns(
        connection: &mut sqlx::PgConnection,
        scope: TenantScope,
        attempt_ids: &[Uuid],
    ) -> Result<std::collections::HashMap<Uuid, Value>, StoreError> {
        if attempt_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows = sqlx::query(
            "SELECT a.id, c.currency, c.amount_nanos, \
                    r.prompt_rate, r.completion_rate, r.cached_prompt_rate, \
                    r.reasoning_completion_rate, r.cache_write_prompt_rate, \
                    r.context_tiers, r.minimum_charge_nanos, r.request_fee_nanos, \
                    a.prompt_tokens, a.completion_tokens, \
                    rtc.cached_input_tokens, rtc.reasoning_output_tokens, rtc.cache_write_input_tokens \
             FROM attempts a \
             JOIN customer_activity_charges c \
               ON c.organization_id=a.organization_id \
              AND c.project_id=a.project_id \
              AND c.attempt_id=a.id \
             JOIN customer_attempt_tariffs b ON b.attempt_id=a.id \
             JOIN customer_tariff_revisions r ON r.id=b.revision_id \
             LEFT JOIN request_token_categories rtc ON rtc.attempt_id=a.id \
             WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=ANY($3) \
               AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(attempt_ids)
        .fetch_all(&mut *connection)
        .await?;

        let mut out = std::collections::HashMap::with_capacity(rows.len());
        for row in rows {
            let attempt_id: Uuid = row.get("id");
            let context_tiers: Vec<crate::ContextPriceTier> =
                match serde_json::from_value(row.get("context_tiers")) {
                    Ok(tiers) => tiers,
                    Err(_) => continue,
                };
            let tariff = AttemptCustomerTariff {
                currency: row.get("currency"),
                prompt_rate: row.get("prompt_rate"),
                completion_rate: row.get("completion_rate"),
                cached_prompt_rate: row.get("cached_prompt_rate"),
                reasoning_completion_rate: row.get("reasoning_completion_rate"),
                cache_write_prompt_rate: row.get("cache_write_prompt_rate"),
                context_tiers,
                minimum_charge_nanos: row.get("minimum_charge_nanos"),
                request_fee_nanos: row.get("request_fee_nanos"),
            };
            let prompt: i64 = row.get("prompt_tokens");
            let completion: i64 = row.get("completion_tokens");
            let settled_total: i64 = row.get("amount_nanos");
            let categories = crate::RequestTokenCategories {
                cached_input_tokens: row.get("cached_input_tokens"),
                cache_write_input_tokens: row.get("cache_write_input_tokens"),
                reasoning_output_tokens: row.get("reasoning_output_tokens"),
            };
            if let Some(breakdown) =
                tariff.compute_breakdown(prompt, completion, Some(categories), settled_total)
                && let Ok(serialized) = serde_json::to_value(breakdown)
            {
                out.insert(attempt_id, serialized);
            }
        }
        Ok(out)
    }

    pub async fn accrue_customer_charge(&self, attempt: Uuid) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let result = Self::accrue_customer_charge_in_tx(&mut tx, attempt).await;
        if result.is_ok() || matches!(result, Err(StoreError::BudgetExceeded)) {
            crate::commit_tx(tx).await?;
        }
        result
    }

    pub(crate) async fn accrue_customer_charge_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        attempt: Uuid,
    ) -> Result<(), StoreError> {
        if Self::accrue_customer_unit_text_in_tx(tx, attempt).await? {
            return Ok(());
        }
        let row=sqlx::query("SELECT a.organization_id,a.project_id,b.revision_id,r.currency,r.prompt_rate,r.completion_rate,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers,r.minimum_charge_nanos,r.request_fee_nanos,a.prompt_tokens,a.completion_tokens,d.cached_input_tokens,d.reasoning_output_tokens,d.cache_write_input_tokens FROM attempts a LEFT JOIN request_token_categories d ON d.attempt_id=a.id JOIN customer_attempt_tariffs b ON b.attempt_id=a.id JOIN customer_tariff_revisions r ON r.id=b.revision_id WHERE a.id=$1 AND a.execution='confirmed_completed' AND a.usage_confidence='provider_reported'").bind(attempt).fetch_optional(&mut **tx).await?;
        if let Some(row) = row {
            let prompt: i64 = row.get("prompt_tokens");
            let completion: i64 = row.get("completion_tokens");
            let tiers: Vec<crate::ContextPriceTier> =
                serde_json::from_value(row.get("context_tiers"))
                    .map_err(|_| StoreError::InvalidPrice)?;
            let selected = crate::select_context_tier(&tiers, prompt)?;
            let selected_threshold = selected.map(|tier| tier.minimum_input_tokens);
            let rates = selected.map_or(
                TokenRates {
                    prompt: row.get("prompt_rate"),
                    completion: row.get("completion_rate"),
                },
                |tier| tier.ordinary,
            );
            let cached = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cached_prompt_rate"),
                |tier| tier.cached_prompt,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("cached_input_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let reasoning = match selected.map_or_else(
                || row.get::<Option<i64>, _>("reasoning_completion_rate"),
                |tier| tier.reasoning_completion,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("reasoning_output_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let written = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cache_write_prompt_rate"),
                |tier| tier.cache_write_prompt,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("cache_write_input_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let amount =
                rates.charge_with_cache_write(prompt, completion, cached, written, reasoning)?;
            let written_tokens = written.map(|(tokens, _)| tokens);
            let cached_tokens = cached.map(|(tokens, _)| tokens);
            let reasoning_tokens = reasoning.map(|(tokens, _)| tokens);
            let amount = crate::pricing::customer_charge_with_fixed(
                amount,
                row.get("request_fee_nanos"),
                row.get("minimum_charge_nanos"),
            )?;
            sqlx::query("INSERT INTO customer_charges(attempt_id,organization_id,project_id,revision_id,currency,amount_nanos,prompt_tokens,completion_tokens,cached_prompt_tokens,reasoning_completion_tokens,cache_write_prompt_tokens,context_minimum_input_tokens) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) ON CONFLICT(attempt_id) DO NOTHING").bind(attempt).bind(row.get::<Uuid,_>("organization_id")).bind(row.get::<Uuid,_>("project_id")).bind(row.get::<Uuid,_>("revision_id")).bind(row.get::<String,_>("currency")).bind(amount).bind(prompt).bind(completion).bind(cached_tokens).bind(reasoning_tokens).bind(written_tokens).bind(selected_threshold).execute(&mut **tx).await?;
        }
        // Serialize with future admission/funding changes on this account. Read
        // the immutable charge, never a client price or Supplier expense.
        let account: Option<Uuid> = sqlx::query_scalar("SELECT c.id FROM customer_balance_accounts c JOIN customer_attempt_balance_accounts b ON b.account_id=c.id AND b.organization_id=c.organization_id AND b.currency=c.currency WHERE b.attempt_id=$1 FOR NO KEY UPDATE OF c")
            .bind(attempt).fetch_optional(&mut **tx).await?;
        if let Some(account) = account {
            sqlx::query("INSERT INTO customer_balance_entries(id,organization_id,account_id,currency,kind,amount_nanos,idempotency_key,project_id,attempt_id) SELECT $1,c.organization_id,b.account_id,c.currency,'charge',-c.amount_nanos,c.attempt_id,c.project_id,c.attempt_id FROM customer_charges c JOIN customer_attempt_balance_accounts b ON b.attempt_id=c.attempt_id AND b.organization_id=c.organization_id AND b.project_id=c.project_id AND b.currency=c.currency WHERE c.attempt_id=$2 AND b.account_id=$3 AND c.amount_nanos>0 ON CONFLICT (attempt_id) WHERE kind='charge' DO NOTHING")
                .bind(Uuid::new_v4()).bind(attempt).bind(account).execute(&mut **tx).await?;
            // A uniqueness conflict is not proof of a matching debit. Validate
            // the immutable posting even when an old reservation was released.
            let posted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_charges c JOIN customer_attempt_balance_accounts b ON b.attempt_id=c.attempt_id AND b.organization_id=c.organization_id AND b.project_id=c.project_id AND b.currency=c.currency WHERE c.attempt_id=$1 AND b.account_id=$2 AND (c.amount_nanos=0 OR EXISTS(SELECT 1 FROM customer_balance_entries e WHERE e.attempt_id=c.attempt_id AND e.kind='charge' AND e.organization_id=c.organization_id AND e.project_id=c.project_id AND e.account_id=b.account_id AND e.currency=c.currency AND e.amount_nanos=-c.amount_nanos)))")
                .bind(attempt).bind(account).fetch_one(&mut **tx).await?;
            if !posted {
                return Err(StoreError::Unresolved);
            }
            sqlx::query("UPDATE customer_balance_reservations SET released_at=now() WHERE attempt_id=$1 AND released_at IS NULL AND EXISTS(SELECT 1 FROM customer_charges WHERE attempt_id=$1)")
                .bind(attempt).execute(&mut **tx).await?;
        }
        Ok(())
    }
    pub async fn recover_customer_charges(
        &self,
        after: Option<Uuid>,
    ) -> Result<(Option<Uuid>, usize), StoreError> {
        Ok(self
            .recover_financial_stage(
                crate::financial_recovery::FinancialStage::CustomerCharge,
                Some(after),
            )
            .await?
            .unwrap_or((after, 0)))
    }
    /// Closed UTC dispatch interval, one currency, no overlaps or unresolved priced usage.
    pub async fn issue_customer_invoice(
        &self,
        scope: TenantScope,
        from: i64,
        to: i64,
        currency: &str,
        key: Uuid,
    ) -> Result<Uuid, StoreError> {
        if from < 0
            || to <= from
            || to - from > 366 * 86_400_000
            || currency.len() != 3
            || !currency.bytes().all(|b| b.is_ascii_uppercase())
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR UPDATE")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        if let Some((id,old_from,old_to,old_currency))=sqlx::query_as::<_,(Uuid,i64,i64,String)>("SELECT id,from_ms,to_ms,currency FROM customer_invoices WHERE organization_id=$1 AND project_id=$2 AND idempotency_key=$3").bind(scope.organization_id).bind(scope.project_id).bind(key).fetch_optional(&mut *tx).await?{if old_from!=from || old_to!=to || old_currency!=currency{return Err(StoreError::Conflict);}return Ok(id);}
        let future: bool = sqlx::query_scalar(
            "SELECT $1>floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
        )
        .bind(to)
        .fetch_one(&mut *tx)
        .await?;
        if future {
            return Err(StoreError::InvalidPrice);
        }
        let overlaps:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_invoices WHERE organization_id=$1 AND project_id=$2 AND currency=$3 AND from_ms<$5 AND to_ms>$4)").bind(scope.organization_id).bind(scope.project_id).bind(currency).bind(from).bind(to).fetch_one(&mut *tx).await?;
        if overlaps {
            return Err(StoreError::Conflict);
        }
        let unresolved: bool = sqlx::query_scalar(include_str!("customer_invoice_unresolved.sql"))
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(currency)
            .bind(from)
            .bind(to)
            .fetch_one(&mut *tx)
            .await?;
        if unresolved {
            return Err(StoreError::Unresolved);
        }
        let (amount,total):(String,i64)=sqlx::query_as("SELECT COALESCE(SUM(c.amount_nanos),0)::text,COUNT(*) FROM customer_invoice_charge_sources c JOIN attempts a ON a.id=c.attempt_id WHERE c.organization_id=$1 AND c.project_id=$2 AND c.currency=$3 AND a.dispatched_at>=to_timestamp($4::double precision/1000) AND a.dispatched_at<to_timestamp($5::double precision/1000)").bind(scope.organization_id).bind(scope.project_id).bind(currency).bind(from).bind(to).fetch_one(&mut *tx).await?;
        if total == 0 {
            return Err(StoreError::Conflict);
        }
        let amount = amount
            .parse::<i64>()
            .map_err(|_| StoreError::AggregateOverflow)?;
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO customer_invoices(id,organization_id,project_id,from_ms,to_ms,currency,amount_nanos,idempotency_key) VALUES($1,$2,$3,$4,$5,$6,$7,$8)").bind(id).bind(scope.organization_id).bind(scope.project_id).bind(from).bind(to).bind(currency).bind(amount).bind(key).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO customer_invoice_entries(invoice_id,organization_id,project_id,attempt_id) SELECT $1,c.organization_id,c.project_id,c.attempt_id FROM customer_invoice_charge_sources c JOIN attempts a ON a.id=c.attempt_id WHERE c.organization_id=$2 AND c.project_id=$3 AND c.currency=$4 AND a.dispatched_at>=to_timestamp($5::double precision/1000) AND a.dispatched_at<to_timestamp($6::double precision/1000)").bind(id).bind(scope.organization_id).bind(scope.project_id).bind(currency).bind(from).bind(to).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO customer_billing_audit(organization_id,project_id,action,resource_id) VALUES($1,$2,'invoice_issued',$3)").bind(scope.organization_id).bind(scope.project_id).bind(id).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(id)
    }
    pub async fn record_customer_payment(
        &self,
        scope: TenantScope,
        invoice: Uuid,
        reference: &str,
    ) -> Result<(), StoreError> {
        let reference = reference.trim();
        if reference.trim().is_empty()
            || reference.len() > 200
            || reference.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM customer_invoices WHERE id=$1 AND organization_id=$2 AND project_id=$3 FOR UPDATE").bind(invoice).bind(scope.organization_id).bind(scope.project_id).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        if let Some(prior) = sqlx::query_scalar::<_, String>(
            "SELECT payment_reference FROM customer_invoice_payments WHERE invoice_id=$1",
        )
        .bind(invoice)
        .fetch_optional(&mut *tx)
        .await?
        {
            return if prior == reference {
                Ok(())
            } else {
                Err(StoreError::Conflict)
            };
        }
        // This API records a full external invoice payment, not a top-up or a
        // partial payment. Balance-bound charges must settle through their
        // pinned account, even if recovery has not posted the debit yet.
        // Inspect the immutable binding rather than racing the debit worker.
        let receivable: bool = sqlx::query_scalar(
            "SELECT i.amount_nanos>0 AND EXISTS(SELECT 1 FROM customer_invoice_entries e WHERE e.invoice_id=i.id) AND NOT EXISTS(SELECT 1 FROM customer_invoice_entries e JOIN customer_attempt_balance_accounts b ON b.attempt_id=e.attempt_id WHERE e.invoice_id=i.id) FROM customer_invoices i WHERE i.id=$1 AND i.organization_id=$2 AND i.project_id=$3",
        )
        .bind(invoice)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut *tx)
        .await?;
        if !receivable {
            return Err(StoreError::Conflict);
        }
        let duplicate: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_invoice_payments WHERE payment_reference=$1)",
        )
        .bind(reference)
        .fetch_one(&mut *tx)
        .await?;
        if duplicate {
            return Err(StoreError::Conflict);
        }
        let inserted = sqlx::query(
            "INSERT INTO customer_invoice_payments(invoice_id,payment_reference) VALUES($1,$2) ON CONFLICT DO NOTHING",
        )
        .bind(invoice)
        .bind(reference)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO customer_billing_audit(organization_id,project_id,action,resource_id) VALUES($1,$2,'external_payment_recorded',$3)").bind(scope.organization_id).bind(scope.project_id).bind(invoice).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }
    pub async fn customer_billing(&self, scope: TenantScope) -> Result<Value, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let (balances, invoices): (Value, Value) =
            sqlx::query_as(include_str!("customer_billing_summary.sql"))
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .fetch_one(&mut *tx)
                .await?;
        let (unresolved, unpriced): (String, String) =
            sqlx::query_as(include_str!("customer_billing_pending.sql"))
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .fetch_one(&mut *tx)
                .await?;
        let mut prices = Self::customer_model_prices_in_tx(&mut tx, scope).await?;
        // Match model discovery: an enabled personally funded route does not
        // expose a customer selling price, even if a legacy tariff exists.
        let personal: Vec<String> = sqlx::query_scalar("SELECT m.alias FROM vendor_models m JOIN vendors v ON v.id=m.vendor_id JOIN personal_vendor_ownership o ON o.vendor_id=v.id WHERE (o.organization_id=$1 OR o.access_scope='internal') AND m.enabled AND niu_model_has_enabled_vendor(m.alias)")
            .bind(scope.organization_id).fetch_all(&mut *tx).await?;
        for alias in &personal {
            prices.remove(alias);
        }
        let tariffs: Vec<Value> = prices
            .into_iter()
            .map(|(alias, mut price)| {
                price["model_alias"] = json!(alias);
                price
            })
            .collect();
        let billing_mode: String = sqlx::query_scalar(
            "SELECT billing_mode FROM customer_unit_configuration WHERE singleton",
        )
        .fetch_one(&mut *tx)
        .await?;
        let unit_balances: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(item ORDER BY definition_revision DESC), '[]'::jsonb) \
             FROM ( \
                 SELECT d.revision AS definition_revision, \
                        jsonb_build_object( \
                            'definition_revision', d.revision::text, \
                            'name', d.name, \
                            'display_precision', d.display_precision, \
                            'atoms_per_unit', '1000000000', \
                            'held_atoms', COALESCE(( \
                                SELECT sum(r.end_atom - r.first_atom)::numeric \
                                FROM customer_unit_reserved_ranges r \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                                  AND NOT EXISTS (SELECT 1 FROM customer_unit_resolutions c WHERE c.attempt_id = h.attempt_id) \
                            ), 0)::text, \
                            'charged_atoms', COALESCE(( \
                                SELECT sum(c.charged_atoms)::numeric \
                                FROM customer_unit_resolutions c \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                                  AND c.kind = 'charge' \
                            ), 0)::text, \
                            'restored_atoms', COALESCE(( \
                                SELECT sum(rest.end_atom - rest.first_atom)::numeric \
                                FROM customer_unit_restorations rest \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                            ), 0)::text, \
                            'net_charged_atoms', (COALESCE(( \
                                SELECT sum(c.charged_atoms)::numeric \
                                FROM customer_unit_resolutions c \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                                  AND c.kind = 'charge' \
                            ), 0) - COALESCE(( \
                                SELECT sum(rest.end_atom - rest.first_atom)::numeric \
                                FROM customer_unit_restorations rest \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                            ), 0))::text, \
                            'charged_requests', COALESCE(( \
                                SELECT count(*)::bigint \
                                FROM customer_unit_resolutions c \
                                JOIN customer_unit_reservations h USING (attempt_id) \
                                WHERE h.organization_id = $1 AND h.project_id = $2 \
                                  AND h.definition_revision = d.revision \
                                  AND c.kind = 'charge' \
                            ), 0) \
                        ) AS item \
                 FROM customer_unit_definitions d \
                 WHERE d.revision = (SELECT max(revision) FROM customer_unit_definitions) \
                    OR EXISTS ( \
                        SELECT 1 FROM customer_unit_reservations h \
                        WHERE h.organization_id = $1 AND h.project_id = $2 AND h.definition_revision = d.revision \
                    ) \
             ) q",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut *tx)
        .await?;
        let unit_tariffs: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(item ORDER BY model_alias), '[]'::jsonb) \
             FROM ( \
                 SELECT DISTINCT ON (t.model_alias) \
                        t.model_alias, \
                        jsonb_build_object( \
                            'model_alias', t.model_alias, \
                            'revision', t.revision::text, \
                            'definition_revision', t.definition_revision::text, \
                            'unit_name', d.name, \
                            'display_precision', d.display_precision, \
                            'atoms_per_unit', '1000000000', \
                            'price', t.price, \
                            'created_at', t.created_at \
                        ) AS item \
                 FROM customer_unit_text_tariffs t \
                 JOIN customer_unit_definitions d ON d.revision = t.definition_revision \
                 WHERE NOT (t.model_alias = ANY($1::text[])) \
                 ORDER BY t.model_alias, t.revision DESC \
             ) q",
        )
        .bind(&personal)
        .fetch_one(&mut *tx)
        .await?;
        let unit_media_tariffs: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(item ORDER BY model_alias, channel, resolution, reference_video), '[]'::jsonb) \
             FROM ( \
                 SELECT DISTINCT ON (t.model_alias, t.channel, t.resolution, t.reference_video) \
                        t.model_alias, t.channel, t.resolution, t.reference_video, \
                        jsonb_build_object( \
                            'model_alias', t.model_alias, \
                            'channel', t.channel, \
                            'resolution', t.resolution, \
                            'reference_video', t.reference_video, \
                            'meter', t.meter, \
                            'revision', t.revision::text, \
                            'definition_revision', t.definition_revision::text, \
                            'unit_name', d.name, \
                            'display_precision', d.display_precision, \
                            'atoms_per_unit', '1000000000', \
                            'price', t.price, \
                            'created_at', t.created_at \
                        ) AS item \
                 FROM customer_unit_media_tariffs t \
                 JOIN customer_unit_definitions d ON d.revision = t.definition_revision \
                 WHERE NOT (t.model_alias = ANY($1::text[])) \
                 ORDER BY t.model_alias, t.channel, t.resolution, t.reference_video, t.revision DESC \
             ) q",
        )
        .bind(&personal)
        .fetch_one(&mut *tx)
        .await?;
        let unit_charges: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(item), '[]'::jsonb) \
             FROM ( \
                 SELECT jsonb_build_object( \
                            'reference', a.public_reference, \
                            'model_alias', o.model_alias, \
                            'request_kind', CASE WHEN EXISTS ( \
                                SELECT 1 FROM media_recovery_routes m \
                                WHERE m.organization_id = a.organization_id AND m.project_id = a.project_id AND m.attempt_id = a.id \
                            ) THEN 'video' ELSE 'inference' END, \
                            'definition_revision', uc.definition_revision::text, \
                            'unit_name', uc.unit_name, \
                            'display_precision', uc.display_precision, \
                            'atoms_per_unit', '1000000000', \
                            'charged_atoms', uc.charged_atoms::text, \
                            'restored_atoms', uc.restored_atoms::text, \
                            'net_atoms', uc.net_atoms::text, \
                            'charged_at', uc.charged_at \
                        ) AS item \
                 FROM customer_activity_unit_charges uc \
                 JOIN attempts a ON a.id = uc.attempt_id AND a.organization_id = uc.organization_id AND a.project_id = uc.project_id \
                 JOIN operations o ON o.id = a.operation_id AND o.organization_id = a.organization_id AND o.project_id = a.project_id \
                 WHERE uc.organization_id = $1 AND uc.project_id = $2 \
                 ORDER BY uc.charged_at DESC, uc.attempt_id DESC \
                 LIMIT 100 \
             ) q",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut *tx)
        .await?;

        // AI1 266: Workspace-scoped recent incomplete request events (strictly opaque
        // workspace-local incident references, zero upstream/provider/procurement details)
        // plus latest completed customer charge for one-click inspection.
        let recent_incomplete_events: Value = sqlx::query_scalar(
            "SELECT COALESCE(jsonb_agg(item ORDER BY max_created_at DESC, incident_reference DESC), '[]'::jsonb) \
             FROM ( \
                 SELECT \
                     ev.incident_reference, \
                     ev.max_created_at, \
                     jsonb_build_object( \
                         'incident_reference', ev.incident_reference, \
                         'model', ev.model_alias, \
                         'incomplete_operations', ev.incomplete_operations, \
                         'status', ev.status, \
                         'first_observed_at', to_char(ev.min_created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                         'last_observed_at', to_char(ev.max_created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                         'latest_success_after_at', ( \
                             SELECT to_char(MAX(succ_a.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
                             FROM attempts succ_a \
                             JOIN operations succ_o ON succ_o.id = succ_a.operation_id \
                             WHERE succ_a.organization_id = $1 \
                               AND succ_a.project_id = $2 \
                               AND succ_a.execution = 'confirmed_completed' \
                               AND succ_a.created_at > ev.max_created_at \
                               AND ( \
                                   succ_o.model_alias = ev.model_alias \
                                   OR EXISTS ( \
                                       SELECT 1 FROM managed_attempt_routes mar2 \
                                       JOIN vendor_models vm2 ON vm2.alias = mar2.model_alias \
                                       JOIN vendors v2 ON v2.id = vm2.vendor_id \
                                       WHERE mar2.attempt_id = succ_a.id \
                                         AND COALESCE(niu_public_model_id(v2.api_base, vm2.upstream_model), vm2.canonical_model_id, vm2.alias) = ev.model_alias \
                                   ) \
                               ) \
                         ) \
                     ) AS item \
                 FROM ( \
                     SELECT \
                         iwe.reference AS incident_reference, \
                         COALESCE( \
                             CASE WHEN NOT EXISTS(SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id=v.id) \
                                  THEN COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.canonical_model_id, \
                                       (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed \
                                        AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', i.model_alias)) LIMIT 1)) \
                             END, \
                             i.model_alias \
                         ) AS model_alias, \
                         CASE WHEN i.resolved_at IS NULL \
                               AND (i.credential_version IS NULL OR i.credential_version = v.credential_effective_revision) \
                              THEN 'active' ELSE 'resolved' END AS status, \
                         COUNT(DISTINCT a.operation_id)::bigint AS incomplete_operations, \
                         MIN(a.created_at) AS min_created_at, \
                         MAX(a.created_at) AS max_created_at \
                     FROM incident_workspace_events iwe \
                     JOIN connection_incidents i ON i.id = iwe.incident_id \
                     JOIN vendors v ON v.id = i.vendor_id \
                     LEFT JOIN vendor_models vm ON vm.alias = i.model_alias \
                     JOIN connection_incident_observations cio ON cio.incident_id = i.id \
                     JOIN attempts a ON a.id = cio.attempt_id \
                     WHERE iwe.organization_id = $1 AND iwe.project_id = $2 \
                       AND a.organization_id = $1 AND a.project_id = $2 \
                       AND NOT EXISTS ( \
                           SELECT 1 FROM attempts succ \
                           WHERE succ.operation_id = a.operation_id \
                             AND succ.execution = 'confirmed_completed' \
                       ) \
                     GROUP BY iwe.reference, 2, 3 \
                     ORDER BY MAX(a.created_at) DESC \
                     LIMIT 10 \
                 ) ev \
             ) q",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut *tx)
        .await?;

        let latest_charge: Option<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object( \
                 'attempt_id', a.id, \
                 'reference', a.public_reference, \
                 'model', o.model_alias, \
                 'currency', c.currency, \
                 'amount_nanos', c.amount_nanos::text, \
                 'occurred_at', to_char(COALESCE(a.completed_at, a.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
             ) \
             FROM customer_activity_charges c \
             JOIN attempts a ON a.id = c.attempt_id AND a.organization_id = c.organization_id AND a.project_id = c.project_id \
             JOIN operations o ON o.id = a.operation_id AND o.organization_id = a.organization_id AND o.project_id = a.project_id \
             WHERE c.organization_id = $1 AND c.project_id = $2 \
             ORDER BY COALESCE(a.completed_at, a.created_at) DESC, a.id DESC \
             LIMIT 1",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_optional(&mut *tx)
        .await?;

        crate::commit_tx(tx).await?;
        Ok(json!({
            "billing_mode": billing_mode,
            "balances": balances,
            "unit_balances": unit_balances,
            "unresolved": unresolved,
            "unpriced": unpriced,
            "tariffs": tariffs,
            "unit_tariffs": unit_tariffs,
            "unit_media_tariffs": unit_media_tariffs,
            "unit_charges": unit_charges,
            "invoices": invoices,
            "recent_incomplete_events": recent_incomplete_events,
            "latest_charge": latest_charge
        }))
    }
    /// Invoice identity is immutable; distinguish absence from an empty line family.
    pub async fn customer_invoice_exists(
        &self,
        scope: TenantScope,
        invoice: Uuid,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_invoices WHERE id=$1 AND organization_id=$2 AND project_id=$3)")
            .bind(invoice).bind(scope.organization_id).bind(scope.project_id)
            .fetch_one(&self.pool).await?)
    }

    pub async fn customer_invoice_media_lines(
        &self,
        scope: TenantScope,
        invoice: Uuid,
        after: Option<Uuid>,
    ) -> Result<(Vec<Value>, Option<Uuid>), StoreError> {
        let mut rows: Vec<(Uuid, Value)> =
            sqlx::query_as(include_str!("customer_invoice_media_lines.sql"))
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .bind(invoice)
                .bind(after)
                .fetch_all(&self.pool)
                .await?;
        let next = if rows.len() > 100 {
            rows.truncate(100);
            rows.last().map(|(id, _)| *id)
        } else {
            None
        };
        Ok((rows.into_iter().map(|(_, line)| line).collect(), next))
    }
    pub async fn customer_invoice_lines(
        &self,
        scope: TenantScope,
        invoice: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        Ok(
            sqlx::query_scalar(include_str!("customer_invoice_lines.sql"))
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .bind(invoice)
                .fetch_all(&self.pool)
                .await?,
        )
    }
}

pub(crate) async fn reserve_customer_balance_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: TenantScope,
    attempt: Uuid,
    maximum_nanos: i64,
) -> Result<(), StoreError> {
    if maximum_nanos < 0 {
        return Err(StoreError::InvalidPrice);
    }
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
        .bind(scope.organization_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::Conflict)?;
    reserve_customer_balance_prelocked_org_in_tx(tx, scope, attempt, maximum_nanos).await
}

/// Optimized balance reservation for callers that already hold `FOR SHARE` on `organizations`.
/// Acquires `FOR NO KEY UPDATE` on `customer_balance_accounts` and `FOR UPDATE` on `attempts`,
/// evaluates existing reservation & funding capacity in one query, then inserts the hold.
pub(crate) async fn reserve_customer_balance_prelocked_org_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: TenantScope,
    attempt: Uuid,
    maximum_nanos: i64,
) -> Result<(), StoreError> {
    if maximum_nanos < 0 {
        return Err(StoreError::InvalidPrice);
    }
    // Lock customer_balance_accounts FOR NO KEY UPDATE first (preserving exact lock order:
    // organizations -> customer_balance_accounts -> attempts), verify execution/funding,
    // and insert the reservation in one single writable-CTE round-trip.
    let row: Option<(String, Option<i64>, Option<bool>, bool)> = sqlx::query_as(
        "WITH locked_account AS MATERIALIZED (\
            SELECT c.id, c.currency, c.unlimited_credit, c.posted_balance_nanos, c.credit_limit_nanos \
            FROM customer_balance_accounts c \
            JOIN customer_attempt_balance_accounts b \
              ON b.account_id = c.id AND b.organization_id = c.organization_id AND b.currency = c.currency \
            WHERE b.attempt_id = $1 AND b.organization_id = $2 AND b.project_id = $3 \
            FOR NO KEY UPDATE OF c\
         ), locked_attempt AS MATERIALIZED (\
            SELECT a.execution \
            FROM attempts a \
            JOIN locked_account la ON true \
            WHERE a.id = $1 AND a.organization_id = $2 AND a.project_id = $3 \
            FOR UPDATE OF a\
         ), checked AS MATERIALIZED (\
            SELECT la.id AS account_id, la.currency, lat.execution, \
                   r.amount_nanos AS prior_amount, \
                   CASE WHEN r.attempt_id IS NULL THEN NULL ELSE (r.released_at IS NULL) END AS prior_held, \
                   (la.unlimited_credit OR (la.posted_balance_nanos + la.credit_limit_nanos - niu_customer_account_outstanding(la.id) >= $4)) AS funded \
            FROM locked_account la \
            JOIN locked_attempt lat ON true \
            LEFT JOIN customer_balance_reservations r ON r.attempt_id = $1\
         ), ins AS (\
            INSERT INTO customer_balance_reservations(attempt_id, organization_id, account_id, currency, amount_nanos) \
            SELECT $1, $2, c.account_id, c.currency, $4 \
            FROM checked c \
            WHERE c.execution = 'not_sent' AND c.prior_amount IS NULL AND c.funded \
            RETURNING 1\
         ) \
         SELECT c.execution, c.prior_amount, c.prior_held, c.funded \
         FROM checked c",
    )
    .bind(attempt)
    .bind(scope.organization_id)
    .bind(scope.project_id)
    .bind(maximum_nanos)
    .fetch_optional(&mut **tx)
    .await
    .map_err(crate::accounting::map_reservation_error)?;
    let (execution, prior_amount, prior_held, funded) = row.ok_or(StoreError::Conflict)?;
    if execution != "not_sent" {
        return Err(StoreError::Conflict);
    }
    if let (Some(amount), Some(held)) = (prior_amount, prior_held) {
        return if amount == maximum_nanos && held {
            Ok(())
        } else {
            Err(StoreError::Conflict)
        };
    }
    if !funded {
        return Err(StoreError::BudgetExceeded);
    }
    Ok(())
}

pub(crate) async fn reserve_customer_balance_for_locked_account_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    attempt: Uuid,
    account: Uuid,
    execution: &str,
    maximum_nanos: i64,
) -> Result<(), StoreError> {
    if maximum_nanos < 0 {
        return Err(StoreError::InvalidPrice);
    }
    if execution != "not_sent" {
        return Err(StoreError::Conflict);
    }
    let prior: Option<(i64, bool)> = sqlx::query_as("SELECT amount_nanos,released_at IS NULL FROM customer_balance_reservations WHERE attempt_id=$1")
            .bind(attempt).fetch_optional(&mut **tx).await?;
    if let Some((amount, held)) = prior {
        return if amount == maximum_nanos && held {
            Ok(())
        } else {
            Err(StoreError::Conflict)
        };
    }
    let funded: bool = sqlx::query_scalar("SELECT a.unlimited_credit OR (a.posted_balance_nanos+a.credit_limit_nanos-niu_customer_account_outstanding(a.id)>=$2) FROM customer_balance_accounts a WHERE a.id=$1")
            .bind(account).bind(maximum_nanos).fetch_one(&mut **tx).await?;
    if !funded {
        return Err(StoreError::BudgetExceeded);
    }
    sqlx::query("INSERT INTO customer_balance_reservations(attempt_id,organization_id,account_id,currency,amount_nanos) SELECT attempt_id,organization_id,account_id,currency,$2 FROM customer_attempt_balance_accounts WHERE attempt_id=$1")
        .bind(attempt)
        .bind(maximum_nanos)
        .execute(&mut **tx)
        .await
        .map_err(crate::accounting::map_reservation_error)?;
    Ok(())
}

/// Standard-unit Credits summary for the platform customer list. The largest
/// positive unit is shown; the current definition breaks ties at equal amounts.
/// No lot, provenance or atom detail leaves this projection.
fn platform_customer_credit_summary(rows: &[(String, i16, i64, bool)]) -> Value {
    if rows.is_empty() {
        return Value::Null;
    }
    let primary = rows.iter().position(|row| row.2 > 0).unwrap_or(0);
    let (name, display_precision, available_atoms, _) = &rows[primary];
    let additional_units = rows
        .iter()
        .enumerate()
        .filter(|(index, row)| *index != primary && row.2 > 0)
        .count();
    json!({
        "name": name,
        "display_precision": display_precision,
        "available": format_customer_unit_decimal(*available_atoms, *display_precision),
        "additional_units": additional_units
    })
}

/// Exact standard-unit decimal string, keeping every represented nanounit and
/// padding to the configured display precision. Never rounds a positive value to zero.
fn format_customer_unit_decimal(atoms: i64, display_precision: i16) -> String {
    const NANOS_PER_UNIT: u64 = 1_000_000_000;
    let negative = atoms < 0;
    let absolute = atoms.unsigned_abs();
    let whole = absolute / NANOS_PER_UNIT;
    let remainder = absolute % NANOS_PER_UNIT;
    let mut fraction = format!("{remainder:09}");
    while fraction.ends_with('0') {
        fraction.pop();
    }
    while fraction.len() < display_precision.clamp(0, 9) as usize {
        fraction.push('0');
    }
    let number = if fraction.is_empty() {
        whole.to_string()
    } else {
        format!("{whole}.{fraction}")
    };
    if negative {
        format!("-{number}")
    } else {
        number
    }
}

#[cfg(test)]
mod platform_credit_summary_tests {
    use super::{format_customer_unit_decimal, platform_customer_credit_summary};

    #[test]
    fn formats_exact_standard_units_without_rounding_to_zero() {
        assert_eq!(format_customer_unit_decimal(0, 2), "0.00");
        assert_eq!(format_customer_unit_decimal(69_000_000_000, 2), "69.00");
        assert_eq!(format_customer_unit_decimal(1_500_000, 2), "0.0015");
        assert_eq!(format_customer_unit_decimal(1_234_000_000_000, 0), "1234");
        assert_eq!(format_customer_unit_decimal(-1_500_000_000, 2), "-1.50");
    }

    #[test]
    fn chooses_a_positive_unit_and_counts_the_rest() {
        let summary = platform_customer_credit_summary(&[
            ("Niu Credits".to_string(), 2, 0, true),
            ("Legacy Credits".to_string(), 2, 12_500_000_000, false),
        ]);
        assert_eq!(summary["name"], "Legacy Credits");
        assert_eq!(summary["available"], "12.50");
        assert_eq!(summary["additional_units"], 0);
    }

    #[test]
    fn charge_breakdown_reconciles_flat_same_rate_cache_explicit_zero_and_fixed_fees() {
        use super::AttemptCustomerTariff;

        // BI1 409: 42 input @ $1/1M ($0.000042) + 6 output @ $2/1M ($0.000012) = $0.000054
        let flat = AttemptCustomerTariff {
            currency: "USD".to_owned(),
            prompt_rate: 1_000_000_000,
            completion_rate: 2_000_000_000,
            cached_prompt_rate: None,
            reasoning_completion_rate: None,
            cache_write_prompt_rate: None,
            context_tiers: vec![],
            minimum_charge_nanos: 0,
            request_fee_nanos: 0,
        };
        let b1 = flat.compute_breakdown(42, 6, None, 54_000).unwrap();
        assert_eq!(b1.total_nanos, "54000");
        assert!(!b1.cached_prompt_rate_separate);
        assert_eq!(b1.lines.len(), 2);
        assert_eq!(b1.lines[0].kind, "input");
        assert_eq!(b1.lines[0].amount_nanos, "42000");
        assert_eq!(b1.lines[1].kind, "output");
        assert_eq!(b1.lines[1].amount_nanos, "12000");

        // BG1 401: missing cached_prompt_rate bills all 12,616 input tokens at $0.50/1M and notes 12,585 cached at same rate
        let same_rate_cache = AttemptCustomerTariff {
            currency: "USD".to_owned(),
            prompt_rate: 500_000_000,
            completion_rate: 1_500_000_000,
            cached_prompt_rate: None,
            reasoning_completion_rate: None,
            cache_write_prompt_rate: None,
            context_tiers: vec![],
            minimum_charge_nanos: 0,
            request_fee_nanos: 0,
        };
        let cats = crate::RequestTokenCategories {
            cached_input_tokens: Some(12_585),
            cache_write_input_tokens: None,
            reasoning_output_tokens: None,
        };
        let b2 = same_rate_cache
            .compute_breakdown(12_616, 9, Some(cats), 6_321_500)
            .unwrap();
        assert_eq!(b2.total_nanos, "6321500");
        assert!(!b2.cached_prompt_rate_separate);
        assert_eq!(
            b2.cached_prompt_tokens_included_in_input.as_deref(),
            Some("12585")
        );
        assert_eq!(b2.lines[0].tokens.as_deref(), Some("12616"));
        assert_eq!(b2.lines[0].amount_nanos, "6308000");
        assert_eq!(
            b2.lines[0].cached_tokens_included_at_same_rate.as_deref(),
            Some("12585")
        );
        assert_eq!(b2.lines[1].tokens.as_deref(), Some("9"));
        assert_eq!(b2.lines[1].amount_nanos, "13500");

        // Explicit zero cached_prompt_rate splits 31 non-cached + 12,585 cached @ $0
        let explicit_zero_cache = AttemptCustomerTariff {
            cached_prompt_rate: Some(0),
            ..same_rate_cache
        };
        let b3 = explicit_zero_cache
            .compute_breakdown(12_616, 9, Some(cats), 29_000)
            .unwrap();
        assert!(b3.cached_prompt_rate_separate);
        assert_eq!(b3.cached_prompt_tokens_included_in_input, None);
        assert_eq!(b3.lines[0].kind, "input");
        assert_eq!(b3.lines[0].tokens.as_deref(), Some("31"));
        assert_eq!(b3.lines[0].amount_nanos, "15500");
        assert_eq!(b3.lines[1].kind, "cached_input");
        assert_eq!(b3.lines[1].tokens.as_deref(), Some("12585"));
        assert_eq!(b3.lines[1].rate_per_million_nanos.as_deref(), Some("0"));
        assert_eq!(b3.lines[1].amount_nanos, "0");
        assert_eq!(b3.lines[2].kind, "output");
        assert_eq!(b3.lines[2].amount_nanos, "13500");
    }
}
