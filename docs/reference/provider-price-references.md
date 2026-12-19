# Provider price references

Comparison made on 2026-12-16 against the public [OpenRouter model list](https://openrouter.ai/api/v1/models). The table uses USD per million synchronous text tokens in input / output order. Cache and context rules can change the comparison. The reference is a marketplace quote, with no guarantee of the same rate at a direct endpoint.

| Model | Direct | OpenRouter | Direct billing decision |
| --- | --- | --- | --- |
| [GPT-5.4](https://developers.openai.com/api/docs/models/gpt-5.4) | 2.50 / 15 | 2.50 / 15 | Cached input 0.25. Above 272,000 input tokens use 5 / 22.50 and 0.50 cached. |
| [GPT-5.4 mini](https://developers.openai.com/api/docs/models/gpt-5.4-mini) | 0.75 / 4.50 | 0.75 / 4.50 | Cached input 0.075. |
| [GPT-4.1](https://developers.openai.com/api/docs/models/gpt-4.1) | 2 / 8 | 2 / 8 | Cached input 0.50. |
| [GPT-4o mini](https://developers.openai.com/api/docs/models/gpt-4o-mini) | 0.15 / 0.60 | 0.15 / 0.60 | Cached input 0.075. |
| [Claude Sonnet 4.6](https://platform.claude.com/docs/en/about-claude/pricing) | 3 / 15 | 3 / 15 | Read 0.30. Five-minute and one-hour writes cost 3.75 and 6. |
| [Claude Opus 4.6](https://platform.claude.com/docs/en/about-claude/pricing) | 5 / 25 | 5 / 25 | Read 0.50. Write rates are 6.25 and 10. |
| [Claude Haiku 4.5](https://platform.claude.com/docs/en/about-claude/pricing) | 1 / 5 | 1 / 5 | Read 0.10. Write rates are 1.25 and 2. |
| [Gemini 3.1 Pro Preview](https://aistudio.google.com/docs/pricing#gemini-3.1-pro-preview) | 2 / 12 | 2 / 12 | Above 200,000 tokens both quote 4 / 18. Check modality, storage and tool fees independently. |
| [Qwen3.6 Plus, International](https://www.alibabacloud.com/help/en/model-studio/model-pricing) | 0.50 / 3 | 0.325 / 1.95 | Above 256K, direct 2 / 6 versus 1.30 / 3.90. Using marketplace rates for direct calls would understate both bands by 35%. |
| [DeepSeek V4 Pro](https://api-docs.deepseek.com/quick_start/pricing) | 0.66 / 1.98 off-peak, 1.32 / 3.96 peak | 0.50038 / 1.5804 | Cache hits cost 0.022 or 0.044 directly versus 0.23 on OpenRouter. Compare each meter independently. |
| [GLM-5, international](https://docs.z.ai/guides/overview/pricing) | 1 / 3.20 | 1 / 3.20 | Cached input 0.20. Mainland accounts require a separate price. |
| [MiniMax M4](https://platform.minimax.io/docs/guides/pricing-paygo) | 0.80 / 3.10 | 0.80 / 3.10 | Cached input 0.05. |

The gateway reads the public catalog during discovery without sending a provider key. A direct endpoint needs its own reviewed price or confirmed agreement. Unknown prices, unsupported time windows and ambiguous model identities require review. The current single cache-write meter uses the one-hour ceiling when both durations exist. This can overestimate short-lived writes. A peak-rate bound likewise cannot establish the actual off-peak invoice. Text comparisons exclude separately billed tools, media, storage, taxes, regional surcharges and negotiated rates.
