-- Keep the fast-path paid-route guard aligned with priced_admission.rs.
-- Patch only the cost predicate in the versioned admission function.
DO $migration$
DECLARE
    original text;
    needle constant text := 'pr.prompt_rate > 1 OR pr.completion_rate > 1';
BEGIN
    SELECT pg_get_functiondef(p.oid) INTO STRICT original
    FROM pg_proc p
    WHERE p.proname = 'niu_admit_priced_gateway_fast'
      AND p.pronamespace = current_schema()::regnamespace;
    IF array_length(string_to_array(original, needle), 1) <> 2 THEN
        RAISE EXCEPTION 'unexpected provider cost predicate in fast admission';
    END IF;
    EXECUTE replace(original, needle, 'pr.purchase_request_fee_nanos > 0 OR ' || needle);
END;
$migration$;
