-- Concurrent requests share workspace guardrails and account reservations.
-- Allow brief bursts to queue inside the atomic admission, without replaying
-- an attempt or changing pool defaults, settlement or reporting lock limits.
ALTER FUNCTION niu_admit_priced_gateway_fast(
    UUID, UUID, UUID, UUID, UUID, TEXT, TEXT, TEXT,
    TEXT, BIGINT, UUID, TEXT, BIGINT, BIGINT, TEXT, TEXT,
    BIGINT, TEXT, BOOLEAN, BIGINT, BIGINT, BIGINT, TEXT, BIGINT,
    UUID[], UUID, BIGINT, BIGINT, BOOLEAN, BOOLEAN, BOOLEAN
) SET lock_timeout = '2s';
