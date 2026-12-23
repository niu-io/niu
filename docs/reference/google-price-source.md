# Google AI Studio price sync

Set `NIU_PRICING_OPENROUTER_API_KEY` on the gateway to a platform-owned OpenRouter key and restart. Set the spending limit on this dedicated key. Without it, stored references remain readable but synchronization is unavailable. No workspace key, customer balance or customer prompt is involved.

In **Providers → Settings → Public prices**, add `https://aistudio.google.com/docs/pricing` or a single section such as `https://aistudio.google.com/docs/pricing#gemini-nano-banana-3`. The gateway always fetches the fixed HTTPS page without redirects. Only the public model ID and section paragraphs are sent to Qwen3.8 Flash. DeepSeek V4.1 Flash gets one fallback attempt on failure. Global tools, agent pricing and sections without an explicit model ID are outside this model price list.

Choose **Save and sync** to queue work. Daily checks run 24 hours after the previous attempt. **Sync now** checks the page immediately and reuses validated unchanged sections. Multiple gateway processes share PostgreSQL leases. Requests are bounded to 35 seconds, 6,000 completion tokens per attempt and 80 sections per page. A crashed worker's lease expires after two hours.

After sync, search for an exact model and expand the evidence. Review tier, units, conditions, dates and source before use. Validation checks amount evidence and priced paragraphs. It cannot guarantee the meaning of every field. A failed check retains prior prices for inspection. Historical extractions live in `official_pricing_snapshots`. A sync does not publish, verify, reprice or enable a model.

Enter 80 to estimate 80% of list price. A model percentage overrides the Provider percentage. A fixed USD amount overrides both for the same tier, meter, unit and condition. Clear overrides to resume inheritance. An eligible empty Standard text draft can be filled explicitly in **Models and costs**. Confirm through the existing procurement flow. Image, conditional and unsupported meters remain review-only. Per-image examples cover output only. Never substitute them for text or total request costs.

The JavaScript administrator client exposes `getProviderPriceSource` and `updateProviderPriceSource`. Use the returned revision (zero on creation). Pass ordered fixed amounts as decimal strings or null, together with the current model digest. After a conflict, reread before editing. Poll while queued or running and inspect failures on partial results.
