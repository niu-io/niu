//! Atomic, audited cross-currency customer balance conversions.
//!
//! Moves genuinely spendable positive posted balance (excluding active holds and
//! credit lines) from a legacy currency account into the target currency account
//! via paired immutable `adjustment` ledger entries and an immutable conversion
//! receipt. Exact retries with the same `(organization_id, idempotency_key)` and
//! identical inputs return the original receipt; conflicting reuse returns
//! `StoreError::Conflict`.

use crate::{OperatorAuditActor, Store, StoreError};
use sqlx::Row;
use uuid::Uuid;

/// Exact decimal exchange rate parsed into an integer rational `numerator / denominator`
/// with up to 9 fractional decimal places (never floating-point).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactExchangeRate {
    pub numerator: u128,
    pub denominator: u128,
}

impl ExactExchangeRate {
    /// Parse a positive decimal string like `"7"`, `"7.0"`, `"7.25"`, or `"0.138888889"`.
    pub fn parse(raw: &str) -> Result<Self, StoreError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed != raw || trimmed.len() > 32 {
            return Err(StoreError::InvalidPrice);
        }
        if trimmed.starts_with('+') || trimmed.starts_with('-') {
            return Err(StoreError::InvalidPrice);
        }
        let mut parts = trimmed.split('.');
        let whole_str = parts.next().ok_or(StoreError::InvalidPrice)?;
        let frac_str = parts.next();
        if parts.next().is_some() {
            return Err(StoreError::InvalidPrice);
        }
        if whole_str.is_empty()
            || !whole_str.bytes().all(|b| b.is_ascii_digit())
            || whole_str.len() > 12
        {
            return Err(StoreError::InvalidPrice);
        }
        let whole = whole_str
            .parse::<u128>()
            .map_err(|_| StoreError::InvalidPrice)?;
        let (numerator, denominator) = match frac_str {
            None => (whole, 1_u128),
            Some(frac) => {
                if frac.is_empty() || frac.len() > 9 || !frac.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(StoreError::InvalidPrice);
                }
                let scale = 10_u128
                    .checked_pow(frac.len() as u32)
                    .ok_or(StoreError::InvalidPrice)?;
                let frac_val = frac.parse::<u128>().map_err(|_| StoreError::InvalidPrice)?;
                let num = whole
                    .checked_mul(scale)
                    .and_then(|v| v.checked_add(frac_val))
                    .ok_or(StoreError::InvalidPrice)?;
                (num, scale)
            }
        };
        if numerator == 0 {
            return Err(StoreError::InvalidPrice);
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// Convert `source_amount_nanos` using exact integer arithmetic (flooring sub-nanounit
    /// remainders) and verify the result fits in positive `i64`.
    pub fn convert_nanos(self, source_amount_nanos: i64) -> Result<i64, StoreError> {
        if source_amount_nanos <= 0 {
            return Err(StoreError::InvalidPrice);
        }
        let product = (source_amount_nanos as u128)
            .checked_mul(self.numerator)
            .ok_or(StoreError::InvalidPrice)?;
        let target = product / self.denominator;
        if target == 0 || target > i64::MAX as u128 {
            return Err(StoreError::InvalidPrice);
        }
        Ok(target as i64)
    }
}

pub struct CustomerBalanceConversionInput<'a> {
    pub source_currency: &'a str,
    pub target_currency: &'a str,
    /// Optional exact nanounits to debit from `source_currency`. When `None`,
    /// converts the full positive spendable posted balance (`posted - outstanding`).
    pub source_amount_nanos: Option<i64>,
    pub exchange_rate: &'a str,
    pub reason: &'a str,
    pub idempotency_key: Uuid,
}

impl CustomerBalanceConversionInput<'_> {
    fn validate(&self) -> Result<ExactExchangeRate, StoreError> {
        let valid_currency = |c: &str| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase());
        if !valid_currency(self.source_currency)
            || !valid_currency(self.target_currency)
            || self.source_currency == self.target_currency
            || self.source_amount_nanos.is_some_and(|v| v <= 0)
            || self.reason.is_empty()
            || self.reason != self.reason.trim()
            || self.reason.chars().count() > 500
            || self.reason.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidPrice);
        }
        ExactExchangeRate::parse(self.exchange_rate)
    }
}

impl Store {
    async fn conversion_receipt_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        organization: Uuid,
        conversion_id: Uuid,
    ) -> Result<serde_json::Value, StoreError> {
        sqlx::query_scalar(
            r#"SELECT jsonb_build_object(
                'id', c.id,
                'organization_id', c.organization_id,
                'source_currency', c.source_currency,
                'target_currency', c.target_currency,
                'source_amount_nanos', c.source_amount_nanos::text,
                'target_amount_nanos', c.target_amount_nanos::text,
                'exchange_rate', c.exchange_rate,
                'reason', c.reason,
                'idempotency_key', c.idempotency_key,
                'debit_entry_id', c.debit_entry_id,
                'credit_entry_id', c.credit_entry_id,
                'source_balance_after_nanos', src.posted_balance_nanos::text,
                'target_balance_after_nanos', dst.posted_balance_nanos::text,
                'created_at', c.created_at
            )
            FROM customer_balance_conversions c
            JOIN customer_balance_accounts src ON src.id = c.source_account_id
            JOIN customer_balance_accounts dst ON dst.id = c.target_account_id
            WHERE c.organization_id = $1 AND c.id = $2"#,
        )
        .bind(organization)
        .bind(conversion_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::Conflict)
    }

    /// Atomically convert spendable positive balance from `source_currency` into
    /// `target_currency` with an immutable audit receipt and idempotency key.
    pub async fn convert_customer_balance(
        &self,
        organization: Uuid,
        input: CustomerBalanceConversionInput<'_>,
        actor: OperatorAuditActor,
    ) -> Result<serde_json::Value, StoreError> {
        let rate = input.validate()?;
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR NO KEY UPDATE")
            .bind(organization)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;

        // Check idempotency replay before locking accounts.
        let prior = sqlx::query(
            "SELECT id, source_currency, target_currency, source_amount_nanos, \
                    target_amount_nanos, exchange_rate, reason \
             FROM customer_balance_conversions \
             WHERE organization_id = $1 AND idempotency_key = $2",
        )
        .bind(organization)
        .bind(input.idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(row) = prior {
            let saved_id: Uuid = row.get("id");
            let saved_src: String = row.get("source_currency");
            let saved_dst: String = row.get("target_currency");
            let saved_src_amt: i64 = row.get("source_amount_nanos");
            let saved_rate: String = row.get("exchange_rate");
            let saved_reason: String = row.get("reason");
            let amount_matches = input
                .source_amount_nanos
                .is_none_or(|requested| requested == saved_src_amt);
            if saved_src == input.source_currency
                && saved_dst == input.target_currency
                && saved_rate == input.exchange_rate
                && saved_reason == input.reason
                && amount_matches
            {
                let receipt =
                    Self::conversion_receipt_in_tx(&mut tx, organization, saved_id).await?;
                crate::commit_tx(tx).await?;
                return Ok(receipt);
            }
            return Err(StoreError::Conflict);
        }

        // Ensure target account exists before locking accounts in canonical currency order.
        sqlx::query(
            "INSERT INTO customer_balance_accounts(id, organization_id, currency) \
             VALUES($1, $2, $3) ON CONFLICT(organization_id, currency) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(organization)
        .bind(input.target_currency)
        .execute(&mut *tx)
        .await?;

        let (first_cur, second_cur) = if input.source_currency < input.target_currency {
            (input.source_currency, input.target_currency)
        } else {
            (input.target_currency, input.source_currency)
        };
        let locked_rows = sqlx::query(
            "SELECT id, currency, posted_balance_nanos::text AS posted_balance_text, \
                    niu_customer_account_outstanding(id)::text AS outstanding_text \
             FROM customer_balance_accounts \
             WHERE organization_id = $1 AND currency IN ($2, $3) \
             ORDER BY currency ASC \
             FOR NO KEY UPDATE",
        )
        .bind(organization)
        .bind(first_cur)
        .bind(second_cur)
        .fetch_all(&mut *tx)
        .await?;

        let mut source_account: Option<(Uuid, i128, i128)> = None;
        let mut target_account_id: Option<Uuid> = None;
        for row in locked_rows {
            let cur: String = row.try_get("currency")?;
            let id: Uuid = row.try_get("id")?;
            if cur == input.source_currency {
                let posted_str: String = row.try_get("posted_balance_text")?;
                let outstanding_str: String = row.try_get("outstanding_text")?;
                let posted = posted_str
                    .parse::<i128>()
                    .map_err(|_| StoreError::AggregateOverflow)?;
                let outstanding = outstanding_str
                    .parse::<i128>()
                    .map_err(|_| StoreError::AggregateOverflow)?;
                source_account = Some((id, posted, outstanding));
            } else if cur == input.target_currency {
                target_account_id = Some(id);
            }
        }
        let (source_account_id, source_posted, source_outstanding) =
            source_account.ok_or(StoreError::BudgetExceeded)?;
        let target_account_id = target_account_id.ok_or(StoreError::Conflict)?;

        // Only genuinely available positive posted funds (excluding active reservations
        // and credit lines) may be converted out of the legacy currency.
        let convertible_i128 = (source_posted - source_outstanding).max(0);
        let source_amount_nanos = match input.source_amount_nanos {
            Some(requested) => {
                if (requested as i128) > convertible_i128 {
                    return Err(StoreError::BudgetExceeded);
                }
                requested
            }
            None => {
                if convertible_i128 <= 0 {
                    return Err(StoreError::BudgetExceeded);
                }
                i64::try_from(convertible_i128).map_err(|_| StoreError::AggregateOverflow)?
            }
        };
        let target_amount_nanos = rate.convert_nanos(source_amount_nanos)?;

        // Ensure idempotency key is not already occupied on either account.
        let occupied: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM customer_balance_entries \
             WHERE account_id IN ($1, $2) AND idempotency_key = $3)",
        )
        .bind(source_account_id)
        .bind(target_account_id)
        .bind(input.idempotency_key)
        .fetch_one(&mut *tx)
        .await?;
        if occupied {
            return Err(StoreError::Conflict);
        }

        let debit_entry_id = Uuid::new_v4();
        let credit_entry_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO customer_balance_entries \
             (id, organization_id, account_id, currency, kind, amount_nanos, idempotency_key) \
             VALUES ($1, $2, $3, $4, 'adjustment', $5, $6)",
        )
        .bind(debit_entry_id)
        .bind(organization)
        .bind(source_account_id)
        .bind(input.source_currency)
        .bind(-source_amount_nanos)
        .bind(input.idempotency_key)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO customer_balance_entries \
             (id, organization_id, account_id, currency, kind, amount_nanos, idempotency_key) \
             VALUES ($1, $2, $3, $4, 'adjustment', $5, $6)",
        )
        .bind(credit_entry_id)
        .bind(organization)
        .bind(target_account_id)
        .bind(input.target_currency)
        .bind(target_amount_nanos)
        .bind(input.idempotency_key)
        .execute(&mut *tx)
        .await?;

        let conversion_id = Uuid::new_v4();
        let (actor_kind, actor_id) = actor.kind_and_id();
        sqlx::query(
            "INSERT INTO customer_balance_conversions \
             (id, organization_id, source_account_id, source_currency, \
              target_account_id, target_currency, debit_entry_id, credit_entry_id, \
              source_amount_nanos, target_amount_nanos, exchange_rate, reason, \
              idempotency_key, actor_kind, actor_operator_id) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
        )
        .bind(conversion_id)
        .bind(organization)
        .bind(source_account_id)
        .bind(input.source_currency)
        .bind(target_account_id)
        .bind(input.target_currency)
        .bind(debit_entry_id)
        .bind(credit_entry_id)
        .bind(source_amount_nanos)
        .bind(target_amount_nanos)
        .bind(input.exchange_rate)
        .bind(input.reason)
        .bind(input.idempotency_key)
        .bind(actor_kind)
        .bind(actor_id)
        .execute(&mut *tx)
        .await?;

        let receipt = Self::conversion_receipt_in_tx(&mut tx, organization, conversion_id).await?;
        crate::commit_tx(tx).await?;
        Ok(receipt)
    }

    /// List audited balance conversions for an organization, newest first.
    pub async fn list_customer_balance_conversions(
        &self,
        organization: Uuid,
        limit: i64,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let clamped = limit.clamp(1, 100);
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM organizations WHERE id=$1)")
                .bind(organization)
                .fetch_one(&mut *tx)
                .await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        let rows: Vec<serde_json::Value> = sqlx::query_scalar(
            r#"SELECT jsonb_build_object(
                'id', c.id,
                'organization_id', c.organization_id,
                'source_currency', c.source_currency,
                'target_currency', c.target_currency,
                'source_amount_nanos', c.source_amount_nanos::text,
                'target_amount_nanos', c.target_amount_nanos::text,
                'exchange_rate', c.exchange_rate,
                'reason', c.reason,
                'idempotency_key', c.idempotency_key,
                'debit_entry_id', c.debit_entry_id,
                'credit_entry_id', c.credit_entry_id,
                'created_at', c.created_at
            )
            FROM customer_balance_conversions c
            WHERE c.organization_id = $1
            ORDER BY c.created_at DESC, c.id DESC
            LIMIT $2"#,
        )
        .bind(organization)
        .bind(clamped)
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_exchange_rate_parses_and_converts_without_float_drift() {
        let r7 = ExactExchangeRate::parse("7").unwrap();
        assert_eq!(r7.convert_nanos(97_926_258_443).unwrap(), 685_483_809_101);

        let r72 = ExactExchangeRate::parse("7.2").unwrap();
        assert_eq!(r72.convert_nanos(1_000_000_000).unwrap(), 7_200_000_000);

        let r725 = ExactExchangeRate::parse("7.25").unwrap();
        assert_eq!(
            r725.convert_nanos(100_000_000_000).unwrap(),
            725_000_000_000
        );

        for invalid in [
            "",
            "0",
            "0.0",
            "-7.2",
            "+7.2",
            "7.",
            ".5",
            "7.1234567890",
            "abc",
        ] {
            assert!(
                ExactExchangeRate::parse(invalid).is_err(),
                "expected error for {invalid}"
            );
        }
    }
}
