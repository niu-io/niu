#!/usr/bin/env node
/**
 * Unmodified OpenRouter / OpenAI drop-in conformance and callable-model truth verifier.
 *
 * Usage:
 *   NIU_BASE_URL=https://your-niu-instance.example.com \
 *   NIU_API_KEY=niu_sk_... \
 *   node scripts/verify-openrouter-dropin.mjs [--model <id>] [--smoke-all] [--max-models <n>] [--skip-vision] [--skip-responses] [--json]
 *
 * Exit codes:
 *   0  All required conformance checks passed.
 *   1  One or more conformance or callable-model truth checks failed.
 *   2  Invalid CLI usage or missing required configuration.
 */

import process from 'node:process';
import { readFileSync } from 'node:fs';

// Use the public product mark at a realistic vision input size.
function visionInput() {
  const png = readFileSync(new URL('../branding/assets/niu-mark-180.png', import.meta.url));
  return `data:image/png;base64,${png.toString('base64')}`;
}

const VIDEO_MODEL_PATTERN =
  /(?:^|\/|-)(?:seedance|wan2|kling|veo|sora|vidu|hailuo|luma|runway)(?:$|\/|-|\.)/i;

function printUsage() {
  console.log(`Usage:
  NIU_BASE_URL=https://api.niu.io NIU_API_KEY=niu_sk_... node scripts/verify-openrouter-dropin.mjs [options]

Options:
  --base-url <url>      Gateway origin or /v1 base URL (default: env NIU_BASE_URL)
  --api-key <key>       Workspace API key (default: env NIU_API_KEY)
  --model <id>          Explicit chat model ID for deep 7-journey conformance suite
  --image-model <id>    Optional explicit image-capable model ID to verify image generation
  --smoke-all           Smoke-test every callable chat model returned by GET /v1/models
  --max-models <n>      Limit number of models probed in --smoke-all (0 = unlimited)
  --timeout-ms <ms>     Per-request timeout in milliseconds (default: 45000)
  --skip-vision         Skip image_url multimodal check
  --skip-responses      Skip POST /v1/responses drop-in reasoning check
  --json                Emit machine-readable JSON report to stdout
  -h, --help            Show this help text`);
}

function parseArgs(argv) {
  const opts = {
    baseUrl: process.env.NIU_BASE_URL ?? '',
    apiKey: process.env.NIU_API_KEY ?? '',
    model: process.env.NIU_TEST_MODEL ?? '',
    imageModel: process.env.NIU_IMAGE_MODEL ?? '',
    smokeAll: false,
    maxModels: 0,
    timeoutMs: 45_000,
    skipVision: false,
    skipResponses: false,
    json: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '-h' || arg === '--help') {
      printUsage();
      process.exit(0);
    } else if (arg === '--base-url') {
      opts.baseUrl = argv[++i] ?? '';
    } else if (arg === '--api-key') {
      opts.apiKey = argv[++i] ?? '';
    } else if (arg === '--model') {
      opts.model = argv[++i] ?? '';
    } else if (arg === '--image-model') {
      opts.imageModel = argv[++i] ?? '';
    } else if (arg === '--smoke-all') {
      opts.smokeAll = true;
    } else if (arg === '--max-models') {
      opts.maxModels = Number.parseInt(argv[++i] ?? '0', 10);
    } else if (arg === '--timeout-ms') {
      opts.timeoutMs = Number.parseInt(argv[++i] ?? '45000', 10);
    } else if (arg === '--skip-vision') {
      opts.skipVision = true;
    } else if (arg === '--skip-responses') {
      opts.skipResponses = true;
    } else if (arg === '--json') {
      opts.json = true;
    } else {
      console.error(`Unknown argument: ${arg}`);
      printUsage();
      process.exit(2);
    }
  }
  if (!opts.baseUrl || !opts.apiKey) {
    console.error('Error: NIU_BASE_URL (--base-url) and NIU_API_KEY (--api-key) are required.');
    printUsage();
    process.exit(2);
  }
  const normalizedBase = opts.baseUrl.replace(/\/+$/, '');
  opts.v1Base = normalizedBase.endsWith('/v1') ? normalizedBase : `${normalizedBase}/v1`;
  return opts;
}

function hasAdminLeak(text) {
  return /Admin\s*→|Account balances|PlatformCurrencyMismatch/i.test(text);
}

async function apiRequest(opts, path, { method = 'GET', body, accept } = {}) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), opts.timeoutMs);
  const started = Date.now();
  try {
    const headers = {
      Authorization: `Bearer ${opts.apiKey}`,
      'HTTP-Referer': 'https://openrouter-dropin-verifier.example.com',
      'X-Title': 'Niu OpenRouter Drop-In Verifier',
    };
    if (body !== undefined) {
      headers['Content-Type'] = 'application/json';
    }
    if (accept) {
      headers.Accept = accept;
    }
    const res = await fetch(`${opts.v1Base}${path}`, {
      method,
      headers,
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: controller.signal,
    });
    const raw = await res.text();
    let parsed = null;
    try {
      parsed = JSON.parse(raw);
    } catch {
      parsed = null;
    }
    return {
      ok: res.ok,
      status: res.status,
      durationMs: Date.now() - started,
      headers: Object.fromEntries(res.headers.entries()),
      raw,
      json: parsed,
    };
  } finally {
    clearTimeout(timer);
  }
}

function parseSsePayloads(raw) {
  const chunks = [];
  let sawDone = false;
  let errorEvent = null;
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed.startsWith('data:')) continue;
    const payload = trimmed.slice(5).trim();
    if (!payload) continue;
    if (payload === '[DONE]') {
      sawDone = true;
      continue;
    }
    try {
      const parsed = JSON.parse(payload);
      if (parsed?.error) {
        errorEvent = parsed.error;
      } else {
        chunks.push(parsed);
      }
    } catch {
      // ignore non-JSON keepalive comments
    }
  }
  return { chunks, sawDone, errorEvent };
}

function isLikelyChatModel(entry) {
  const id = String(entry?.id ?? '');
  if (!id) return false;
  // Native GenerateContent and Messages routes are not Chat Completions
  // targets. Use name heuristics only for legacy catalogs without flags.
  if (typeof entry?.capabilities?.chat_completions === 'boolean') {
    return entry.capabilities.chat_completions;
  }
  if (VIDEO_MODEL_PATTERN.test(id)) return false;
  if (/(?:^|\/|-)(?:embedding|embed|rerank|whisper|tts|moderation|dall-e|imagen)(?:$|\/|-|\.)/i.test(id)) {
    return false;
  }
  return true;
}

function makeRecorder(opts) {
  const results = [];
  return {
    results,
    record(name, status, detail, durationMs = 0) {
      results.push({ name, status, detail, durationMs });
      if (!opts.json) {
        const icon = status === 'PASS' ? 'PASS' : status === 'SKIP' ? 'SKIP' : status === 'WARN' ? 'WARN' : 'FAIL';
        const suffix = durationMs ? ` (${durationMs}ms)` : '';
        console.log(`[${icon}] ${name}${suffix}${detail ? ` — ${detail}` : ''}`);
      }
    },
  };
}

async function runDropInJourneys(opts, modelId, recorder) {
  // 1. Basic Chat Completion
  {
    const res = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Reply with exactly the word PONG.' }],
        max_tokens: 32,
        temperature: 0,
      },
    });
    if (res.status === 200 && res.json?.object === 'chat.completion' && Array.isArray(res.json?.choices) && res.json.choices.length > 0) {
      recorder.record('chat.basic', 'PASS', `model=${modelId}`, res.durationMs);
    } else {
      recorder.record('chat.basic', 'FAIL', `HTTP ${res.status}: ${res.raw.slice(0, 240)}`, res.durationMs);
    }
  }

  // 2. Streaming Chat Completion (SSE + stream_options.include_usage)
  {
    const res = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      accept: 'text/event-stream',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Say hello in 3 words.' }],
        max_tokens: 32,
        stream: true,
        stream_options: { include_usage: true },
      },
    });
    const sse = parseSsePayloads(res.raw);
    if (res.status === 200 && sse.sawDone && !sse.errorEvent && sse.chunks.length > 0) {
      recorder.record('chat.streaming', 'PASS', `${sse.chunks.length} chunks + [DONE]`, res.durationMs);
    } else {
      recorder.record(
        'chat.streaming',
        'FAIL',
        `HTTP ${res.status} chunks=${sse.chunks.length} done=${sse.sawDone} err=${JSON.stringify(sse.errorEvent)} raw=${res.raw.slice(0, 200)}`,
        res.durationMs,
      );
    }
  }

  // 3. Function Tool Calling + multi-turn tool result (must NEVER 501)
  {
    const tools = [
      {
        type: 'function',
        function: {
          name: 'get_weather',
          description: 'Return current weather for a city.',
          parameters: {
            type: 'object',
            properties: { city: { type: 'string' } },
            required: ['city'],
          },
        },
      },
    ];
    const first = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Call get_weather for Tokyo.' }],
        tools,
        tool_choice: 'auto',
        max_tokens: 64,
      },
    });
    if (first.status !== 200) {
      recorder.record('chat.tools', 'FAIL', `HTTP ${first.status}: ${first.raw.slice(0, 240)}`, first.durationMs);
    } else {
      const assistantMsg = first.json?.choices?.[0]?.message;
      const toolCalls = Array.isArray(assistantMsg?.tool_calls) ? assistantMsg.tool_calls : [];
      if (toolCalls.length > 0) {
        const callId = toolCalls[0]?.id ?? 'call_dropin_1';
        const second = await apiRequest(opts, '/chat/completions', {
          method: 'POST',
          body: {
            model: modelId,
            messages: [
              { role: 'user', content: 'Call get_weather for Tokyo.' },
              assistantMsg,
              { role: 'tool', tool_call_id: callId, content: '{"temp_c":22,"condition":"sunny"}' },
            ],
            tools,
            max_tokens: 64,
          },
        });
        if (second.status === 200) {
          recorder.record('chat.tools', 'PASS', `tool_call + tool_result roundtrip ok`, first.durationMs + second.durationMs);
        } else {
          recorder.record('chat.tools', 'FAIL', `turn 2 HTTP ${second.status}: ${second.raw.slice(0, 240)}`, second.durationMs);
        }
      } else {
        recorder.record('chat.tools', 'PASS', 'accepted without 501 (model answered directly)', first.durationMs);
      }
    }
  }

  // 4. Streaming Tool Calling (must NEVER 501)
  {
    const res = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      accept: 'text/event-stream',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Call get_weather for Paris.' }],
        stream: true,
        max_tokens: 64,
        tools: [
          {
            type: 'function',
            function: {
              name: 'get_weather',
              parameters: {
                type: 'object',
                properties: { city: { type: 'string' } },
                required: ['city'],
              },
            },
          },
        ],
      },
    });
    const sse = parseSsePayloads(res.raw);
    if (res.status === 200 && sse.sawDone && !sse.errorEvent) {
      recorder.record('chat.tools.streaming', 'PASS', `${sse.chunks.length} chunks + [DONE]`, res.durationMs);
    } else {
      recorder.record('chat.tools.streaming', 'FAIL', `HTTP ${res.status}: ${res.raw.slice(0, 240)}`, res.durationMs);
    }
  }

  // 5. Structured JSON Output (json_object & json_schema)
  // Reasoning tokens share the output budget with the required JSON.
  {
    const jsonObj = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Return a JSON object with {"ok": true}.' }],
        response_format: { type: 'json_object' },
        max_tokens: 512,
      },
    });
    let okObj = false;
    if (jsonObj.status === 200) {
      try {
        const parsed = JSON.parse(jsonObj.json?.choices?.[0]?.message?.content ?? '');
        okObj = parsed && typeof parsed === 'object' && !Array.isArray(parsed);
      } catch {
        okObj = false;
      }
    }
    if (okObj) {
      recorder.record('chat.structured.json_object', 'PASS', 'valid JSON object', jsonObj.durationMs);
    } else {
      recorder.record('chat.structured.json_object', 'FAIL', `HTTP ${jsonObj.status}: ${jsonObj.raw.slice(0, 240)}`, jsonObj.durationMs);
    }

    const jsonSchema = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: modelId,
        messages: [{ role: 'user', content: 'Return JSON matching the schema with ok=true.' }],
        response_format: {
          type: 'json_schema',
          json_schema: {
            name: 'dropin_check',
            strict: true,
            schema: {
              type: 'object',
              properties: { ok: { type: 'boolean' } },
              required: ['ok'],
              additionalProperties: false,
            },
          },
        },
        max_tokens: 512,
      },
    });
    let okSchema = false;
    if (jsonSchema.status === 200) {
      try {
        const parsed = JSON.parse(jsonSchema.json?.choices?.[0]?.message?.content ?? '');
        okSchema = typeof parsed?.ok === 'boolean';
      } catch {
        okSchema = false;
      }
    }
    if (okSchema) {
      recorder.record('chat.structured.json_schema', 'PASS', 'valid JSON matching schema', jsonSchema.durationMs);
    } else {
      recorder.record('chat.structured.json_schema', 'FAIL', `HTTP ${jsonSchema.status}: ${jsonSchema.raw.slice(0, 240)}`, jsonSchema.durationMs);
    }
  }

  // 6. OpenRouter / OpenAI drop-in reasoning controls + harmless routing/client hints + nullable optional fields
  {
    const variants = [
      {
        label: 'chat.dropin.reasoning_max_tokens_zero',
        extra: { reasoning: { max_tokens: 0 }, include_reasoning: false },
      },
      {
        label: 'chat.dropin.reasoning_enabled_false',
        extra: { reasoning: { enabled: false } },
      },
      {
        label: 'chat.dropin.reasoning_effort_none',
        extra: { reasoning_effort: 'none' },
      },
      {
        label: 'chat.dropin.openrouter_hints_and_nulls',
        extra: {
          provider: { allow_fallbacks: true, sort: 'price' },
          transforms: ['middle-out'],
          route: 'fallback',
          metadata: { suite: 'openrouter-dropin', caller: 'sdk-conformance' },
          store: false,
          max_completion_tokens: null,
          stream_options: null,
          reasoning: null,
        },
      },
    ];
    for (const variant of variants) {
      const res = await apiRequest(opts, '/chat/completions', {
        method: 'POST',
        body: {
          model: modelId,
          messages: [{ role: 'user', content: 'Reply OK.' }],
          max_tokens: 24,
          ...variant.extra,
        },
      });
      if (res.status === 200 && !hasAdminLeak(res.raw)) {
        recorder.record(variant.label, 'PASS', 'HTTP 200', res.durationMs);
      } else {
        recorder.record(variant.label, 'FAIL', `HTTP ${res.status}: ${res.raw.slice(0, 240)}`, res.durationMs);
      }
    }
  }

  // 7. Multimodal vision data URL (when not skipped)
  if (opts.skipVision) {
    recorder.record('chat.vision.data_url', 'SKIP', 'skipped via --skip-vision');
  } else {
    const res = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: modelId,
        messages: [
          {
            role: 'user',
            content: [
              { type: 'text', text: 'Reply with the single word SEEN.' },
              { type: 'image_url', image_url: { url: visionInput() } },
            ],
          },
        ],
        max_tokens: 24,
      },
    });
    if (res.status === 200) {
      recorder.record('chat.vision.data_url', 'PASS', 'image_url accepted', res.durationMs);
    } else if (res.status === 501 || (res.status === 400 && /image input|vision/i.test(res.raw))) {
      recorder.record('chat.vision.data_url', 'SKIP', `model does not declare image input (${res.status})`, res.durationMs);
    } else {
      recorder.record('chat.vision.data_url', 'FAIL', `HTTP ${res.status}: ${res.raw.slice(0, 240)}`, res.durationMs);
    }
  }

  // 8. Responses API drop-in reasoning disable check
  if (opts.skipResponses) {
    recorder.record('responses.dropin.reasoning_disable', 'SKIP', 'skipped via --skip-responses');
  } else {
    const res = await apiRequest(opts, '/responses', {
      method: 'POST',
      body: {
        model: modelId,
        input: 'Reply OK.',
        max_output_tokens: 32,
        reasoning: { max_tokens: 0 },
      },
    });
    if (res.status === 200) {
      recorder.record('responses.dropin.reasoning_disable', 'PASS', 'HTTP 200', res.durationMs);
    } else if (res.status === 404 || res.status === 501) {
      // Upstream route may be Chat-only (not Responses-enabled), which is expected on non-Responses routes
      if (/reasoning/i.test(res.raw)) {
        recorder.record('responses.dropin.reasoning_disable', 'FAIL', `rejected reasoning disable: HTTP ${res.status} ${res.raw.slice(0, 240)}`, res.durationMs);
      } else {
        recorder.record('responses.dropin.reasoning_disable', 'SKIP', `route does not serve /v1/responses (${res.status})`, res.durationMs);
      }
    } else {
      recorder.record('responses.dropin.reasoning_disable', 'FAIL', `HTTP ${res.status}: ${res.raw.slice(0, 240)}`, res.durationMs);
    }
  }
}

async function runSmokeAllCallable(opts, models, recorder) {
  const candidates = models.filter(isLikelyChatModel);
  const targetModels = opts.maxModels > 0 ? candidates.slice(0, opts.maxModels) : candidates;
  let passed = 0;
  let rateLimited = 0;
  const failures = [];

  for (const entry of targetModels) {
    const id = entry.id;
    let res = await apiRequest(opts, '/chat/completions', {
      method: 'POST',
      body: {
        model: id,
        messages: [{ role: 'user', content: 'Reply OK.' }],
        max_tokens: 16,
      },
    });
    if (res.status === 429) {
      await new Promise((resolve) => setTimeout(resolve, 1500));
      res = await apiRequest(opts, '/chat/completions', {
        method: 'POST',
        body: {
          model: id,
          messages: [{ role: 'user', content: 'Reply OK.' }],
          max_tokens: 16,
        },
      });
    }
    const leakedAdmin = hasAdminLeak(res.raw);
    if (res.status === 200 && !leakedAdmin) {
      passed += 1;
      recorder.record(`smoke.${id}`, 'PASS', 'HTTP 200', res.durationMs);
    } else if (res.status === 429 && !leakedAdmin) {
      rateLimited += 1;
      recorder.record(`smoke.${id}`, 'WARN', `upstream 429 rate-limited (no 503 cooldown)`, res.durationMs);
    } else {
      const reason = `HTTP ${res.status}${leakedAdmin ? ' [ADMIN_LEAK]' : ''}: ${res.raw.slice(0, 220)}`;
      failures.push({ model: id, status: res.status, leakedAdmin, reason });
      recorder.record(`smoke.${id}`, 'FAIL', reason, res.durationMs);
    }
  }

  recorder.record(
    'catalog.callable_truth.summary',
    failures.length === 0 ? 'PASS' : 'FAIL',
    `probed=${targetModels.length} passed=${passed} rate_limited=${rateLimited} failed=${failures.length}`,
  );
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const recorder = makeRecorder(opts);

  // Step 1: Fetch GET /v1/models and assert every returned model is callable === true
  const modelsRes = await apiRequest(opts, '/models');
  if (modelsRes.status !== 200 || !Array.isArray(modelsRes.json?.data)) {
    recorder.record('catalog.list_models', 'FAIL', `HTTP ${modelsRes.status}: ${modelsRes.raw.slice(0, 240)}`, modelsRes.durationMs);
    finish(opts, recorder);
    return;
  }
  const models = modelsRes.json.data;
  const nonCallable = models.filter((m) => m.callable !== true);
  if (nonCallable.length > 0) {
    recorder.record(
      'catalog.list_models',
      'FAIL',
      `GET /v1/models leaked ${nonCallable.length} models with callable !== true: ${nonCallable.slice(0, 5).map((m) => m.id).join(', ')}`,
      modelsRes.durationMs,
    );
  } else if (models.length === 0) {
    recorder.record('catalog.list_models', 'FAIL', 'GET /v1/models returned 0 callable models', modelsRes.durationMs);
    finish(opts, recorder);
    return;
  } else {
    recorder.record('catalog.list_models', 'PASS', `${models.length} callable models`, modelsRes.durationMs);
  }

  // Step 2: Deep 7-journey drop-in conformance on selected model
  const chatModels = models.filter(isLikelyChatModel);
  const selectedModel = opts.model || chatModels[0]?.id;
  if (!selectedModel) {
    recorder.record('dropin.select_model', 'FAIL', 'No chat model available for conformance suite');
  } else {
    await runDropInJourneys(opts, selectedModel, recorder);
  }

  // Step 3: Optional image generation verification (auto-detected if an image-capable model is in /v1/models or --image-model is set)
  const imageModel =
    opts.imageModel ||
    models.find((m) => m?.capabilities?.image_generation === true)?.id ||
    '';
  if (imageModel) {
    const imgRes = await apiRequest(opts, '/images/generations', {
      method: 'POST',
      body: {
        model: imageModel,
        prompt: 'A single red circle centered on a white background.',
        size: '1024x1024',
        n: 1,
      },
    });
    const hasImage =
      imgRes.status === 200 &&
      Array.isArray(imgRes.json?.data) &&
      imgRes.json.data.length > 0 &&
      (Boolean(imgRes.json.data[0]?.b64_json) || Boolean(imgRes.json.data[0]?.url));
    if (hasImage && !hasAdminLeak(imgRes.raw)) {
      recorder.record('images.generations', 'PASS', `model=${imageModel}`, imgRes.durationMs);
    } else {
      recorder.record('images.generations', 'FAIL', `HTTP ${imgRes.status}: ${imgRes.raw.slice(0, 240)}`, imgRes.durationMs);
    }
  } else {
    recorder.record('images.generations', 'SKIP', 'no image-capable model available or specified');
  }

  // Step 4: Optional --smoke-all callable-model truth sweep
  if (opts.smokeAll) {
    await runSmokeAllCallable(opts, models, recorder);
  }

  finish(opts, recorder);
}

function finish(opts, recorder) {
  const failed = recorder.results.filter((r) => r.status === 'FAIL');
  const passed = recorder.results.filter((r) => r.status === 'PASS');
  const skipped = recorder.results.filter((r) => r.status === 'SKIP');
  const warned = recorder.results.filter((r) => r.status === 'WARN');

  if (opts.json) {
    console.log(
      JSON.stringify(
        {
          ok: failed.length === 0,
          summary: {
            passed: passed.length,
            failed: failed.length,
            warned: warned.length,
            skipped: skipped.length,
          },
          results: recorder.results,
        },
        null,
        2,
      ),
    );
  } else {
    console.log(
      `\nSummary: ${passed.length} passed, ${failed.length} failed, ${warned.length} warned, ${skipped.length} skipped`,
    );
  }
  process.exit(failed.length === 0 ? 0 : 1);
}

main().catch((err) => {
  console.error(err instanceof Error ? err.stack ?? err.message : String(err));
  process.exit(1);
});
