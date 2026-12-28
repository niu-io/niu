---
title: "Model Inference & Application Integration Contract"
---


Use this contract when wiring Niu into an application backend or executing authorized model calls during coding-agent verification and evaluations.

## Prerequisites (verify first)

Before sending any inference request, confirm via `GET /v1/key`:

1. `invocation_allowed` is `true`
2. Your target interface appears in `invocation_protocols`
3. Your target model alias (or downstream selected model behind `pool/<slug>`) is permitted in `allowed_models`

Do not send paid requests on a user's behalf without explicit authorization and an agreed test budget.

---

## Authentication & Base URLs

- **Headers**: `Authorization: Bearer <NIU_API_KEY>` or `x-niu-api-key: <NIU_API_KEY>`. Native protocol headers are also accepted on their matching routes: `x-api-key: <NIU_API_KEY>` on `/v1/messages` (Anthropic SDK / Claude Code) and `x-goog-api-key: <NIU_API_KEY>` on `/v1beta/models/...` (Google GenAI SDK).
- **Content-Type**: `application/json`
- **Primary base URL**: `{ORIGIN}/v1` (hosted Niu: `https://niu.io/v1`)
- **Native Gemini-compatible paths**: `{ORIGIN}/v1beta/models/{model}:generateContent` and `{ORIGIN}/v1beta/models/{model}:streamGenerateContent` (both unencoded slash aliases like `google/gemini-2.5-pro:generateContent` and URL-encoded slash aliases like `google%2Fgemini-2.5-pro:generateContent` are supported; JSON array chunks by default, or `?alt=sse` for SSE)

### Standard application SDK environment variables

```sh
# OpenAI SDK / Codex (JavaScript / Python / Go)
OPENAI_BASE_URL="{ORIGIN}/v1"
OPENAI_API_KEY="<NIU_API_KEY>"

# Anthropic SDK / Claude Code (appends /v1/messages automatically; sends x-api-key or Authorization: Bearer)
ANTHROPIC_BASE_URL="{ORIGIN}"
ANTHROPIC_API_KEY="<NIU_API_KEY>"

# Google GenAI SDK with the native /v1beta API (sends x-goog-api-key)
GEMINI_API_KEY="<NIU_API_KEY>"
# Set the service origin and pin the API version for Niu.
# new GoogleGenAI({ apiKey: process.env.GEMINI_API_KEY, httpOptions: { baseUrl: "{ORIGIN}", apiVersion: "v1beta" } })

# Direct Niu SDK / @niu-io/mcp
NIU_BASE_URL="{ORIGIN}/v1"
NIU_API_KEY="<NIU_API_KEY>"
```

Never embed workspace API keys in frontend JavaScript bundles or public repositories.

---

## Supported Inference Interfaces

For Codex CLI on Responses, set `web_search = "disabled"` in the active profile.
The gateway forwards client function namespaces but rejects hosted web search.
For Claude Code, keep `CLAUDE_CODE_MAX_OUTPUT_TOKENS` within the selected route's output limit.

| `invocation_protocols` entry | HTTP Endpoint | MCP Tool | Required Body Fields & Notes |
| --- | --- | --- | --- |
| `chat` | `POST /v1/chat/completions` | `create_chat_completion`, `compare_models` | `model`, `messages`; supports `tools`, `tool_choice`, `response_format`, `reasoning`, `temperature`, `max_completion_tokens`, `stream` |
| `chat` | `POST /v1/images/generations` | — | `model`, `prompt`; optional `size`, `aspect_ratio`, `n`, `response_format` (authorized under `chat`; bridges chat-image routes and dedicated image routes transparently) |
| `responses` | `POST /v1/responses` | `create_response` | Stateless `model`, `input` (string or multi-turn `message`/`function_call`/`function_call_output`/`reasoning`); supports client `function` tools individually or grouped in a `namespace`, `tool_choice`, `parallel_tool_calls`, `reasoning`, `text.format` (`json_object`/`json_schema`), `truncation`, `store: false`, `stream`, and `input_image` (no `previous_response_id` or hosted tools) |
| `messages` | `POST /v1/messages` | `create_message` | `model`, `max_tokens`, `messages`; supports `system`, `tools`, `tool_choice`, `thinking` (`enabled`/`disabled`/`adaptive`), `output_config.effort`, `anthropic-beta` forwarding (strips `claude-code-20250219`, rejects `computer-use-*`), `cache_control`, array `tool_result`, `top_k`, `metadata.user_id`, `stream`, and `image`/`document` blocks |
| `content` | `POST /v1beta/models/{model}:generateContent` / `:streamGenerateContent` | `generate_content` | `contents`, `generationConfig` (optional `maxOutputTokens`, `thinkingConfig`, `responseMimeType`/`Schema`); supports `tools.functionDeclarations`, `toolConfig.functionCallingConfig`, `thoughtSignature`, `inlineData`, and `?alt=sse` or JSON array stream (both unencoded slash aliases like `google/gemini-2.5-pro:generateContent` and URL-encoded slash aliases like `google%2Fgemini-2.5-pro:generateContent` or `pool%2Fassistant:streamGenerateContent` are supported) |
| `embeddings` | `POST /v1/embeddings` | `create_embeddings` | `model`, `input`; optional `encoding_format`, `dimensions`, `user` |
| `decisions` | `POST /v1/decisions` | — | Bounded structured decision (`model`, `input`, `output_schema`); concrete Chat model alias only (`pool/` rejected) |
| `video` | `POST /v1/video/jobs` (+ `POST /v1/video/estimate`, `GET /v1/video/models`) | `create_video_job`, `estimate_video`, `list_video_models` | Async durable job lifecycle; see [Video reference](/docs/reference/video/) |

Every route must also declare its interface capability in `GET /v1/models` (`capabilities.chat_completions`, `streaming`, `tool_calls`, `structured_output`, `messages`, `messages_streaming`, `messages_tools`, `responses`, `generate_content`, `generate_content_streaming`, `embeddings`, ...). A call to an interface the route does not declare is refused before dispatch; check `/v1/models` first.

### Native Gemini surface boundaries

Niu implements Google's native `generateContent` surface, not the Interactions API:

- **Implemented**: `POST {ORIGIN}/v1beta/models/{alias}:generateContent`, `:streamGenerateContent` (JSON array chunks, or SSE with `?alt=sse`), `GET {ORIGIN}/v1beta/models`, `GET {ORIGIN}/v1beta/models/{id}`.
- **Not implemented**: `POST /v1beta/interactions` and `GET /v1beta/interactions/{id}` return `404`; other native actions such as `:countTokens` and `:embedContent` return `501`.
- **Route capabilities**: the route must declare `capabilities.generate_content` (plus `generate_content_streaming` for streaming) in `GET /v1/models`.
- **Headers and query**: `?key=` query credentials are rejected with `400`; send the key in `x-goog-api-key`, `Authorization: Bearer` or `x-niu-api-key`. Inbound client headers (for example `Api-Revision`) are not forwarded upstream.
- **Body and response**: unknown request fields are forwarded unchanged (32 MiB body limit); `modelVersion` in responses is rewritten to the public alias and upstream cost fields are removed.

---

## Workspace Routing Aliases & Request Headers

- **`pool/<slug>` model alias**: Pass `"model": "pool/<slug>"` to select models dynamically according to your [Workspace routing policy](/docs/routing.md). The calling key must authorize the concrete downstream model chosen by the policy.
- **`x-niu-routing-context`**: Optional JSON header (`{"task": "code-review", "stage": "verify"}`) used by `v2` Auto routing context paths before invoking any bounded decider.
- **`X-Niu-Task-ID`**: Optional correlation tag (`1..200` printable ASCII characters) grouping requests in workspace activity and analytics.
- **`x-niu-evaluation`**: Optional binding (`"<evaluation-slug>@<revision>/<sample>"`) linking this attempt to a [Task evaluation](/docs/evaluations.md).
- **`x-niu-log-payloads`**: Set `"false"` to opt out of 24-hour request/response payload capture (`"true"` or `"false"`).

Example Chat Completion request:

```http
POST /v1/chat/completions HTTP/1.1
Host: {ORIGIN_HOST}
Authorization: Bearer niu_...
Content-Type: application/json
X-Niu-Task-ID: assistant-draft-01
x-niu-routing-context: {"task":"summarize","stage":"prod"}
x-niu-log-payloads: false

{
  "model": "pool/default-chat",
  "messages": [
    { "role": "user", "content": "Summarize these three action items." }
  ],
  "max_completion_tokens": 512
}
```

---

## Diagnostics & Billing Reconciliation

HTTP inference responses return the attempt UUID in the **`x-niu-attempt-id`** and **`x-niu-generation-id`** response headers (not inside OpenAI/Anthropic/Gemini JSON bodies), while response bodies carry the completion ID (`id`, e.g. `gen-...`, `chatcmpl-...`, `resp_...`, `msg_...`) and decimal `usage.cost` when settled. MCP inference tools return `attempt_id` directly. Inspect execution telemetry and settled customer billing via:

- **`GET /v1/generations/{id}`** (alias: `GET /v1/generation?id={id}`; MCP: `get_generation`) — `{id}` accepts **either** the attempt UUID from `x-niu-attempt-id` / `x-niu-generation-id` or the response body's completion ID.

Key response fields under `data`:

- `id`, `model`, `provider_model`, `request_kind`
- `created_at`, `dispatched_at`, `completed_at`, `duration_ms`, `timing`
- `execution` (outcome status), `finish_reasons`, `failure`, `output_guardrail_outcome`
- `usage_confidence`, `usage` (prompt, cached read/write, completion, reasoning tokens)
- `customer_charge` (customer-facing settled charge only — `amount_nanos` where `10^9 nanos = 1` currency unit, plus human-readable `amount_decimal`; `null`/unknown does not mean free; Provider procurement costs and margins are never returned)

---

## Error Handling & Safe Retry Rules

- **`401 Unauthorized`**: Invalid, expired, or revoked key (`inspect_key` or prompt re-connection at `/connect`).
- **`403 Forbidden`**: Missing `invocation_allowed`, protocol omitted from `invocation_protocols`, or model outside `allowed_models`. Never attempt workarounds or model substitution; inspect `/v1/key` and inform the user which permission is missing.
- **`402 Payment Required`**: Insufficient organization balance, unfunded `payment_setup_required`, or spending limit reached (non-retryable billing stop — inspect `GET /v1/credits` and prompt the user/admin to fund the organization rather than auto-retrying).
- **`429 Too Many Requests`**: Rate limit (`requests_per_minute`, `tokens_per_minute`, `max_concurrent_requests`) reached. Respect `Retry-After` if present; do not tighten limits silently.
- **`5xx` / timeout**: Because upstream Provider charges may already exist, **do not blindly replay paid inference**. Reconcile first via `GET /v1/generations/{id}` (when you have `attempt_id`), `GET /v1/evaluations/{slug}/attempts` (for tagged evaluation attempts), or `GET /v1/video/jobs` (for video jobs).
