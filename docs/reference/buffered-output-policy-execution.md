# Output inspection and delivery

Current gateways reject activation of nonempty `buffered_full` policies.
Requests with a previously stored mandatory output gate stop before upstream
dispatch. Existing policies retain their original meaning until an owner
revises them. When confidential output must be withheld or redacted, keep the
workload paused. An approved `observe_only` policy collects bounded diagnostic
evidence and offers no withholding or redaction guarantee. Inspection capacity
and recording failures cannot replace an already generated response.

The default built-in mode, workspace overrides, external processing consent
and filter definitions are database-backed. Compare `stored_revision` and
`applied_revision` in the filter administration response. Gateways refresh a
complete snapshot before processing a request. Queued sidecar work rechecks
the workspace consent and configuration fingerprint before sending.

## Historical buffered output execution

This supplements the [Guardrails acceptance matrix](guardrails-acceptance-matrix.md) with two actual S04-3 output-policy executions. It does not close the entire F09 local/external input/output, consent, preview, revision/rollback and failure-coverage criterion.

## Execution boundary

The retained clean Gateway binary is `606f863eee3fb87d0813d42b172748cf1f570f69`. Both the source and final stopped PostgreSQL copies have maximum applied migration 284, independently read from `_sqlx_migrations`; all migration success flags are true. These are migration versions, not table or record counts.

The run uses the saved personal self-funded OpenRouter configuration, an already saved private GPT-4.1 Mini mapping, existing approved verification credit and frozen internal tariff rates. No new funding receipt, external detector, merchant activation or commercial Supplier qualification is created. Original database, prices, configuration and encryption identity are unchanged.

Two real requests each have a 32-output-token limit. Real workspace policy APIs save local output rules with `output.mode = buffered_full`; no preview or fabricated detector result substitutes for execution. A separate canonical generation-record GET for each already executed request verifies upstream usage without another generation.

| Actual request | Saved local output rule | Delivered result | Canonical input/output tokens | Exact customer charge, nanounits |
| --- | --- | --- | --- | ---: |
| Chat completion | Revision 1, pattern `.` with action `block` | HTTP 403, `guardrail_output_withheld`, no generated marker delivered | 20 / 11 | 13,334 |
| Responses | Revision 2, fresh generated-marker pattern with action `redact` | HTTP 200, actual `[REDACTED]` output, marker absent | 18 / 9 | 11,112 |

Both upstream generations finish successfully and have provider-reported usage. Local output blocking/redaction changes delivery rather than erasing executed usage. Neither filtered output length nor the error status is substituted for upstream token counts when charging.

## Independent verification

The verifier reopens source and final stopped databases and checks raw customer response hashes, real canonical Provider records, native attempt quantities and frozen tariff bindings. Upstream generation references and models match their stored identities. Canonical records report successful terminal completion and exactly the token quantities used by native charges. Each charge equals its negative ledger entry, and both customer balance reservations are released.

Native inspected bindings pin policy revisions 1 and 2. Saved policy documents contain the actual local rules, and immutable output decisions record `blocked` and `redacted`. Safe guardrail diagnostics retain the same decisions after Gateway restart. Fresh generated markers appear in neither delivered responses nor these diagnostics. Redaction is verified in actual output text rather than inferred from a policy preview.

Blocked output remains `execution = confirmed_completed`, `usage_confidence = provider_reported` and an independently recorded `output_guardrail_outcome = blocked`. It is not recorded as an upstream request failure. Logs/detail, operation associations, CSV and summary agree with native state and customer charges. Recursive customer-response/report checks exclude Supplier expenses, procurement rates and platform margins; canonical Provider metadata is kept private.

All original twelve request/financial rows retain their complete fingerprints. The final copy contains fourteen attempts and fourteen charges totaling 156,673 nanounits, equal to the charge-ledger total. The two new charges total 24,446 nanounits. There are no open customer holds or funding receipts. The verification key is revoked and all copied processes are stopped.

## Remaining coverage

The requests explicitly disable content capture using `x-niu-log-payloads: false`; the independent reader verifies no capture rows were written for them. This proves the exercised opt-out behavior, not default request/response-content capture safety.

Streamed output enforcement, external detector success, multimodal/tool-output coverage and the rest of the full F09 matrix remain separately classified. These two buffered local rules provide current pinned evidence for their exact paths, without expanding the two-generation budget or silently narrowing S04-3.
