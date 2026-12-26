# Provider public price sync

In **Providers → Settings → Public prices**, choose one anonymous HTTPS source. Use a direct URL without credentials, query strings or redirects. Recognized official pricing landing pages resolve to fixed public documents. The gateway selects the Chinese locale for the registered Volcengine pricing page. It never follows arbitrary redirects. Changing the URL or type resets the reference list and model overrides. Active offers and selling prices remain unchanged.

- **API** reads JSON without an extraction key. OpenRouter uses its published model endpoint. For a custom feed, use the format below with explicit USD or CNY amounts and units. A ratio without a monetary basis cannot establish a price.
- **Document** reads HTML or Markdown tables. Recognized DeepSeek, Qiniu and TypeSafe sources have dedicated parsers. For other supported tables the platform sends column headings and a sample row to the extraction model, then reads amounts from the corresponding cells. Complex layouts and ambiguous dimensions may be omitted. Review partial results against the original page. One-based column numbers in document evidence identify the source cell alongside its table, column headings and row. Merged rows retain their model and conditions. Prices spanning multiple columns, ambiguous values and unsupported units are skipped. Up to 16 distinct table layouts are classified per document, four at a time. Complex tables remain review-only.

| Provider | Suggested pricing document |
|---|---|
| OpenAI | [API pricing](https://developers.openai.com/api/docs/pricing.md) |
| Anthropic | [Claude pricing](https://platform.claude.com/docs/en/about-claude/pricing.md) |
| Qwen China | [Model Studio China](https://help.aliyun.com/zh/model-studio/model-pricing) |
| Qwen international | [Model Studio international](https://www.alibabacloud.com/help/en/model-studio/model-pricing) |
| GLM | [API pricing](https://docs.bigmodel.cn/cn/guide/start/pricing.md) |
| Volcengine | [Ark model pricing](https://docs.volcengine.com/docs/ark/model-pricing) |

```json
{"prices":[{"model":"example","rates":[{"meter":"input_tokens","currency":"USD","amount":"0.30","per_units":1000000,"unit":"token"}]}]}
```

## Platform extraction and Google AI Studio

Set `NIU_PRICING_OPENROUTER_API_KEY` on the gateway to a platform-owned OpenRouter key and restart. Set the spending limit on this dedicated key. Without it, stored references remain readable but only sources requiring model extraction are unavailable. No workspace key, customer balance or customer prompt is involved.

In **Providers → Settings → Public prices**, add `https://aistudio.google.com/docs/pricing` or a single section such as `https://aistudio.google.com/docs/pricing#gemini-nano-banana-3`. For this source the gateway fetches the Google pricing page without redirects. For Google only the public model ID and section paragraphs are sent to Qwen3.8 Flash. DeepSeek V4.1 Flash gets one fallback attempt on failure. Global tools, agent pricing and sections without an explicit model ID are outside this model price list.

Choose **Save and sync** to queue work. Daily checks run 24 hours after the previous attempt. **Sync now** checks the page immediately and reuses validated unchanged sections. Multiple gateway processes share PostgreSQL leases. Requests are bounded to 35 seconds, 6,000 completion tokens per attempt and 80 sections per page. Workers renew their lease every 25 seconds. A crashed worker’s lease expires within 90 seconds of its last renewal. After a successful scan, delisted Google models disappear from current references. If no section can be verified, the previous snapshot remains available for inspection only.

After sync, search for an exact model and expand the evidence. Review tier, units, conditions, dates and source before use. Validation checks amount evidence and priced paragraphs. It cannot guarantee the meaning of every field. A failed check retains prior prices for inspection. Historical extractions live in `official_pricing_snapshots`. A sync does not publish, verify, reprice or enable a model.

Enter 80 to estimate 80% of list price. A model percentage overrides the Provider percentage. A fixed amount in the source currency overrides both for the same tier, meter, unit and condition. Clear overrides to resume inheritance. An eligible empty Standard text draft can be filled explicitly in **Models and costs**. Confirm through the existing procurement flow. Image, conditional and unsupported meters remain review-only. Per-image examples cover output only. Never substitute them for text or total request costs.

The JavaScript administrator client exposes `getProviderPriceSource` and `updateProviderPriceSource`. Send `kind` as `api` or `doc` for source changes. Use the returned revision (zero on creation). Pass ordered fixed amounts as decimal strings or null, together with the current model digest. After a conflict, reread before editing. Poll while queued or running and inspect failures on partial results.

## Apply reviewed costs

Open **Models and costs → More pricing options → Review cost changes**. The current filters determine the scope. The preview compares existing purchase amounts with the discounted Standard rates for the exact upstream ID. Fixed amounts and model percentages take priority. The preview excludes incomplete prices, incompatible schedules, stale fixed overrides, currency changes, shared non-owner routes, multimodal rates and per-request fees. It checks costs against standard prices and applicable promotions. If those checks cannot finish, reload the preview before selecting offers.

Select changes explicitly. Confirming replaces the selected purchase amounts, including previous edits to those amounts. Existing request fees, activation state and selling prices are preserved. The dashboard checks the source revision before submitting. Each offer is saved separately with its expected revision. If a write fails, earlier saves remain committed. Review the saved, unconfirmed and unattempted rows. Refresh to reload current offers and clear the selection before retrying. A lost response may mean a write succeeded.
