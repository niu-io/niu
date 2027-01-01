-- Existing observations, job receipts and charge histories remain untouched.
-- The immutable attestation identifies one accepted correction per expense.
CREATE TABLE platform_probe_reconciliations (
    expense_id UUID PRIMARY KEY REFERENCES platform_probe_expenses(id) ON DELETE RESTRICT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('operator','installation')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    receipt JSONB NOT NULL CHECK (jsonb_typeof(receipt) = 'object'),
    provider_request_id_sha256 TEXT NOT NULL UNIQUE CHECK (provider_request_id_sha256 ~ '^[a-f0-9]{64}$'),
    receipt_sha256 TEXT NOT NULL UNIQUE CHECK (receipt_sha256 ~ '^[a-f0-9]{64}$'),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    CHECK ((actor_kind = 'operator') = (actor_operator_id IS NOT NULL)),
    CHECK (provider_request_id_sha256 <> receipt_sha256),
    CHECK ((receipt->>'client_request_id' = expense_id::text) IS TRUE),
    CHECK ((receipt->>'provider_request_id_sha256' = provider_request_id_sha256) IS TRUE),
    CHECK ((receipt->>'receipt_sha256' = receipt_sha256) IS TRUE),
    CHECK ((receipt->'provider_confirmed' = 'true'::jsonb) IS TRUE)
);

CREATE TRIGGER immutable_platform_probe_reconciliation
BEFORE UPDATE OR DELETE ON platform_probe_reconciliations
FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();
