-- Net charge per completed upstream attempt, pinned by the offer revision.
ALTER TABLE provider_offer_revisions ADD COLUMN purchase_request_fee_nanos bigint NOT NULL DEFAULT 0
    CHECK (purchase_request_fee_nanos BETWEEN 0 AND 1000000000000000
           AND (rate_kind = 'text' OR purchase_request_fee_nanos = 0));
