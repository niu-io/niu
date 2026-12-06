-- Immutable audited cross-currency balance conversions linking an atomic debit
-- adjustment on the legacy source account with a credit adjustment on the target
-- currency account. Allows operators to migrate stranded legacy balances (for
-- example USD balances after switching platform_currency to CNY) without losing
-- ledger provenance or touching active reservations.
CREATE TABLE customer_balance_conversions (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL REFERENCES organizations(id),
    source_account_id UUID NOT NULL,
    source_currency TEXT NOT NULL CHECK (source_currency ~ '^[A-Z]{3}$'),
    target_account_id UUID NOT NULL,
    target_currency TEXT NOT NULL CHECK (target_currency ~ '^[A-Z]{3}$'),
    debit_entry_id UUID NOT NULL UNIQUE,
    credit_entry_id UUID NOT NULL UNIQUE,
    source_amount_nanos BIGINT NOT NULL CHECK (source_amount_nanos > 0),
    target_amount_nanos BIGINT NOT NULL CHECK (target_amount_nanos > 0),
    exchange_rate TEXT NOT NULL CHECK (length(exchange_rate) BETWEEN 1 AND 32),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 500),
    idempotency_key UUID NOT NULL,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator')),
    actor_operator_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (source_currency <> target_currency),
    CHECK (source_account_id <> target_account_id),
    CHECK ((actor_kind = 'operator' AND actor_operator_id IS NOT NULL)
        OR (actor_kind = 'installation' AND actor_operator_id IS NULL)),
    UNIQUE (organization_id, idempotency_key),
    FOREIGN KEY (organization_id, source_account_id, source_currency, debit_entry_id)
        REFERENCES customer_balance_entries(organization_id, account_id, currency, id),
    FOREIGN KEY (organization_id, target_account_id, target_currency, credit_entry_id)
        REFERENCES customer_balance_entries(organization_id, account_id, currency, id)
);

CREATE INDEX customer_balance_conversions_org_created
    ON customer_balance_conversions(organization_id, created_at DESC, id DESC);

CREATE TRIGGER immutable_customer_balance_conversion
    BEFORE UPDATE OR DELETE ON customer_balance_conversions
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

CREATE TRIGGER require_customer_money_conversion_mode
    BEFORE INSERT ON customer_balance_conversions
    FOR EACH ROW EXECUTE FUNCTION require_customer_issuance_mode('currency');
