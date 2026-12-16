---
title: "ProviderCooldown"
description: "Generated TypeScript declaration for ProviderCooldown"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCooldown = {
    policy_revision: 'openrouter-auth-cooldown-v1' | 'gateway-safe-cooldown-v2' | 'gateway-safe-cooldown-v3';
    failure_threshold: 3;
    window_seconds: 60;
    cooldown_seconds: 60;
    active: boolean;
    cooling_down?: boolean;
    awaiting_verification?: boolean;
    recovery_required?: boolean;
    cooldown_until: string | null;
    retry_after_until?: string | null;
    retry_after_remaining_seconds?: number | null;
    tripped_at?: string | null;
    last_failure_http_status?: number | null;
    last_failure_kind?: string | null;
    recovered_at?: string | null;
    recovery_evidence_source?: string | null;
    auto_recheck_state?: string;
    auto_recheck_blocked_reason?: string | null;
    qualifying_failures: number;
};
```
