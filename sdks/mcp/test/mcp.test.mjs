import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import {
  ALL_TOOLSET_GROUPS,
  coreToolDefinitions,
  dispatch,
  formatNanosToDecimal,
  getToolDefinitions,
  HOSTED_BASE_URL,
  parseToolsets,
  promptDefinitions,
  resourceDefinitions,
  resourceTemplates,
  resolveConfig,
  start,
  toolDefinitions,
} from '../dist/index.js';

const SAMPLE_UUID = '11111111-2222-4333-8444-555555555555';
const SAMPLE_UUID_2 = '22222222-3333-4444-8555-666666666666';
const SAMPLE_UUID_3 = '33333333-4444-4555-8666-777777777777';

test('custom configuration requires a workspace key and a /v1 base URL and validates optional env headers', () => {
  assert.throws(() => resolveConfig({}, []), /NIU_API_KEY/);
  assert.throws(() => resolveConfig({ NIU_API_KEY: 'secret' }, []), /NIU_BASE_URL/);
  assert.throws(
    () => resolveConfig({ NIU_API_KEY: 'secret', NIU_BASE_URL: 'https://user:pw@niu.io/v1' }, []),
    /credentials/,
  );
  assert.throws(
    () => resolveConfig({ NIU_API_KEY: 'secret', NIU_BASE_URL: 'https://niu.io/v1', NIU_KEY_ID: 'not-a-uuid' }, []),
    /NIU_KEY_ID/,
  );
  assert.throws(
    () => resolveConfig({ NIU_API_KEY: 'secret', NIU_BASE_URL: 'https://niu.io/v1', NIU_CREDENTIAL_HEADER: 'cookie' }, []),
    /NIU_CREDENTIAL_HEADER/,
  );
  assert.throws(
    () => resolveConfig({ NIU_API_KEY: 'secret', NIU_BASE_URL: 'https://niu.io/v1', NIU_LOG_PAYLOADS: 'maybe' }, []),
    /NIU_LOG_PAYLOADS/,
  );
  const custom = resolveConfig(
    {
      NIU_API_KEY: 'secret',
      NIU_BASE_URL: 'http://127.0.0.1:2555/v1/',
      NIU_KEY_ID: SAMPLE_UUID,
      NIU_CREDENTIAL_HEADER: 'x-niu-api-key',
      NIU_LOG_PAYLOADS: 'false',
      NIU_TASK_ID: 'agent-session-42',
    },
    [],
  );
  assert.equal(custom.baseURL, 'http://127.0.0.1:2555/v1');
  assert.equal(custom.keyId, SAMPLE_UUID);
  assert.equal(custom.credentialHeader, 'x-niu-api-key');
  assert.equal(custom.logPayloads, false);
  assert.equal(custom.taskId, 'agent-session-42');
});

test('the niu.io deployment file pins the hosted origin', () => {
  const pin = JSON.parse(readFileSync(new URL('../hosted/niu.io.json', import.meta.url), 'utf8'));
  assert.equal(pin.deployment, 'niu.io');
  assert.equal(pin.baseURL, HOSTED_BASE_URL);
});

test('hosted configuration pins https://niu.io/v1 and rejects another origin', () => {
  const hosted = resolveConfig({ NIU_API_KEY: 'secret' }, ['--hosted']);
  assert.equal(hosted.baseURL, 'https://niu.io/v1');
  assert.equal(hosted.deployment, 'hosted');
  assert.throws(
    () => resolveConfig({ NIU_API_KEY: 'secret', NIU_BASE_URL: 'http://127.0.0.1:2555/v1' }, ['--hosted']),
    /https:\/\/niu\.io\/v1/,
  );
});

test('tools list models and send the requested model without choosing another', async () => {
  const calls = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      calls.push({ url, authorization: init.headers.authorization, headers: init.headers, body: init.body });
      if (url.endsWith('/v1/models')) {
        return json({
          object: 'list',
          data: [
            { id: 'fast', customer_pricing: { currency: 'USD', prompt_rate: '1' } },
            { id: 'unpriced-dev', customer_pricing: null },
          ],
        });
      }
      return json(
        {
          id: 'attempt',
          model: JSON.parse(init.body).model,
          choices: [{ message: { role: 'assistant', content: 'Hello' }, finish_reason: 'stop' }],
          usage: null,
        },
        { 'x-niu-attempt-id': SAMPLE_UUID },
      );
    },
  };
  const models = await dispatch(client, rpc('tools/call', { name: 'list_models', arguments: {} }));
  assert.equal(JSON.parse(models).result.isError, undefined);
  assert.match(JSON.parse(models).result.content[0].text, /"id":"fast"/);

  const filtered = await dispatch(
    client,
    rpc('tools/call', { name: 'list_models', arguments: { search: 'FAST', priced_only: true } }),
  );
  const filteredData = JSON.parse(JSON.parse(filtered).result.content[0].text);
  assert.equal(filteredData.data.length, 1);
  assert.equal(filteredData.data[0].id, 'fast');

  const missing = await dispatch(
    client,
    rpc('tools/call', { name: 'create_chat_completion', arguments: { messages: [{ role: 'user', content: 'Hi' }] } }),
  );
  assert.equal(JSON.parse(missing).result.isError, true);
  assert.match(JSON.parse(missing).result.content[0].text, /model is required/);

  const chat = await dispatch(
    client,
    rpc('tools/call', {
      name: 'create_chat_completion',
      arguments: {
        model: 'fast',
        messages: [{ role: 'user', content: 'Hi' }],
        temperature: 0.2,
        max_tokens: 128,
        response_format: { type: 'json_object' },
        log_payloads: false,
        task_id: 'review-1',
      },
    }),
  );
  const body = JSON.parse(JSON.parse(chat).result.content[0].text);
  assert.equal(body.model, 'fast');
  assert.equal(body.choices[0].message.content, 'Hello');
  assert.equal(body.usage, null);
  assert.equal(body.attempt_id, SAMPLE_UUID);
  assert.equal(calls[0].authorization, 'Bearer workspace-key');
  const sentChat = JSON.parse(calls[2].body);
  assert.equal(sentChat.model, 'fast');
  assert.equal(sentChat.temperature, 0.2);
  assert.equal(sentChat.max_tokens, 128);
  assert.deepEqual(sentChat.response_format, { type: 'json_object' });
  assert.equal(calls[2].headers['x-niu-log-payloads'], 'false');
  assert.equal(calls[2].headers['x-niu-task-id'], 'review-1');
});

test('inspect_key, list_catalog_models, get_generation, compare_models, and multi-protocol inference tools work end-to-end', async () => {
  const seen = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      seen.push({ url, method: init.method, body: init.body ? JSON.parse(init.body) : undefined });
      if (url === 'https://niu.io/v1/key') {
        return json({
          data: {
            label: 'ci-agent',
            allowed_models: ['fast', 'reasoner'],
            spending_limits: [{ currency: 'USD', remaining_allowance_nanos: '5000000000' }],
          },
        });
      }
      if (url === 'https://niu.io/catalog/v1/models') {
        return json({
          object: 'list',
          data: [
            { id: 'fast', capabilities: { chat_completions: true, responses: true, embeddings: false } },
            { id: 'embed-1', capabilities: { chat_completions: false, responses: false, embeddings: true } },
          ],
        });
      }
      if (url === `https://niu.io/v1/generations/${SAMPLE_UUID}`) {
        return json({
          data: {
            id: SAMPLE_UUID,
            model: 'fast',
            customer_charge: { status: 'charged', currency: 'USD', amount_nanos: '1200' },
          },
        });
      }
      if (url === 'https://niu.io/v1/chat/completions') {
        const req = JSON.parse(init.body);
        if (req.model === 'broken') {
          return {
            ok: false,
            status: 429,
            headers: headerMap({ 'x-niu-error-code': 'key_request_rate_exceeded', 'retry-after': '60' }),
            text: async () => JSON.stringify({ error: { message: 'Rate limit exceeded' } }),
          };
        }
        return json(
          {
            id: `chat-${req.model}`,
            model: req.model,
            choices: [{ index: 0, message: { role: 'assistant', content: `Reply from ${req.model}` }, finish_reason: 'stop' }],
            usage: { prompt_tokens: 4, completion_tokens: 6 },
          },
          { 'x-niu-attempt-id': SAMPLE_UUID },
        );
      }
      if (url === 'https://niu.io/v1/responses') {
        return json(
          {
            id: 'resp_1',
            object: 'response',
            status: 'completed',
            model: 'fast',
            output: [{ type: 'message', role: 'assistant', content: [{ type: 'output_text', text: 'Responses output' }] }],
          },
          { 'x-niu-attempt-id': SAMPLE_UUID_2 },
        );
      }
      if (url === 'https://niu.io/v1/messages') {
        return json({
          id: 'msg_1',
          type: 'message',
          role: 'assistant',
          model: 'claude-sonnet',
          content: [{ type: 'text', text: 'Anthropic output' }],
          stop_reason: 'end_turn',
        });
      }
      if (url === 'https://niu.io/v1beta/models/gemini-2.5-flash:generateContent') {
        return json({
          candidates: [{ index: 0, content: { role: 'model', parts: [{ text: 'Gemini output' }] }, finishReason: 'STOP' }],
          modelVersion: 'gemini-2.5-flash',
        });
      }
      if (url === 'https://niu.io/v1/embeddings') {
        return json({
          object: 'list',
          model: 'embed-1',
          data: [{ index: 0, embedding: [0.1, 0.2, 0.3] }],
        });
      }
      throw new Error(`Unexpected URL: ${url}`);
    },
  };

  const keyRes = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'inspect_key', arguments: {} })));
  assert.equal(JSON.parse(keyRes.result.content[0].text).data.label, 'ci-agent');

  const catalogRes = JSON.parse(
    await dispatch(client, rpc('tools/call', { name: 'list_catalog_models', arguments: { capability: 'embeddings' } })),
  );
  const catalogData = JSON.parse(catalogRes.result.content[0].text);
  assert.equal(catalogData.data.length, 1);
  assert.equal(catalogData.data[0].id, 'embed-1');

  const genRes = JSON.parse(
    await dispatch(client, rpc('tools/call', { name: 'get_generation', arguments: { id: SAMPLE_UUID } })),
  );
  assert.equal(JSON.parse(genRes.result.content[0].text).data.customer_charge.amount_nanos, '1200');

  const compareRes = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'compare_models',
        arguments: {
          models: ['fast', 'broken'],
          messages: [{ role: 'user', content: 'Review this' }],
        },
      }),
    ),
  );
  const compared = JSON.parse(compareRes.result.content[0].text).results;
  assert.equal(compared.length, 2);
  assert.equal(compared[0].ok, true);
  assert.equal(compared[0].response.choices[0].message.content, 'Reply from fast');
  assert.equal(compared[0].response.attempt_id, SAMPLE_UUID);
  assert.equal(compared[1].ok, false);
  assert.equal(compared[1].gateway_code, 'key_request_rate_exceeded');
  assert.match(compared[1].error, /retry_after=60/);

  const respTool = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_response',
        arguments: { model: 'fast', input: 'Hello Responses', instructions: 'Be concise' },
      }),
    ),
  );
  const respBody = JSON.parse(respTool.result.content[0].text);
  assert.equal(respBody.output_text, 'Responses output');
  assert.equal(respBody.attempt_id, SAMPLE_UUID_2);

  const msgTool = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_message',
        arguments: { model: 'claude-sonnet', max_tokens: 256, messages: [{ role: 'user', content: 'Hi' }] },
      }),
    ),
  );
  assert.equal(JSON.parse(msgTool.result.content[0].text).content[0].text, 'Anthropic output');

  const geminiTool = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'generate_content',
        arguments: {
          model: 'gemini-2.5-flash',
          contents: [{ role: 'user', parts: [{ text: 'Hello Gemini' }] }],
          generationConfig: { maxOutputTokens: 128 },
        },
      }),
    ),
  );
  assert.equal(JSON.parse(geminiTool.result.content[0].text).modelVersion, 'gemini-2.5-flash');

  const embTool = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_embeddings',
        arguments: { model: 'embed-1', input: ['hello world'] },
      }),
    ),
  );
  assert.deepEqual(JSON.parse(embTool.result.content[0].text).data[0].embedding, [0.1, 0.2, 0.3]);
});

test('create_response, create_message, generate_content, and list_catalog_models support expanded native protocol parameters', async () => {
  const captured = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'niu_secret_key',
    fetch: async (url, init) => {
      captured.push({ url, headers: init.headers, body: init.body ? JSON.parse(init.body) : undefined });
      if (url === 'https://niu.io/catalog/v1/models') {
        return json({
          object: 'list',
          data: [{ id: 'gemini-2.5', capabilities: { generate_content: true, generate_content_streaming: true } }],
        });
      }
      if (url === 'https://niu.io/v1/responses') {
        return json({
          id: 'resp_2',
          object: 'response',
          status: 'completed',
          model: 'gpt-5',
          output: [{ type: 'function_call', call_id: 'call_1', name: 'lookup', arguments: '{"q":"niu"}' }],
        });
      }
      if (url === 'https://niu.io/v1/messages') {
        return json({
          id: 'msg_2',
          type: 'message',
          role: 'assistant',
          model: 'claude-sonnet',
          content: [{ type: 'thinking', thinking: 'ok', signature: 'sig' }, { type: 'text', text: 'Done' }],
          stop_reason: 'end_turn',
        });
      }
      if (url === 'https://niu.io/v1beta/models/gemini-2.5:generateContent') {
        return json({
          candidates: [{ index: 0, content: { role: 'model', parts: [{ functionCall: { name: 'lookup', args: {} } }] }, finishReason: 'STOP' }],
          modelVersion: 'gemini-2.5',
        });
      }
      throw new Error(`Unexpected URL: ${url}`);
    },
  };

  const cat = JSON.parse(await dispatch(client, rpc('tools/call', {
    name: 'list_catalog_models',
    arguments: { capability: 'generate_content_streaming' },
  })));
  assert.equal(JSON.parse(cat.result.content[0].text).data.length, 1);

  const resp = JSON.parse(await dispatch(client, rpc('tools/call', {
    name: 'create_response',
    arguments: {
      model: 'gpt-5',
      input: [{ role: 'user', content: [{ type: 'input_text', text: 'Call lookup' }] }],
      tools: [{ type: 'function', name: 'lookup', parameters: { type: 'object' } }],
      tool_choice: 'required',
      reasoning: { effort: 'low' },
      store: false,
    },
  })));
  const respData = JSON.parse(resp.result.content[0].text);
  assert.equal(respData.function_calls[0].name, 'lookup');

  await dispatch(client, rpc('tools/call', {
    name: 'create_message',
    arguments: {
      model: 'claude-sonnet',
      max_tokens: 2048,
      thinking: { type: 'enabled', budget_tokens: 1024 },
      output_config: { effort: 'high' },
      top_k: 40,
      metadata: { user_id: 'agent-1' },
      anthropic_beta: ['interleaved-thinking-2025-05-14'],
      messages: [{ role: 'user', content: 'Think first' }],
    },
  }));
  assert.equal(captured[2].headers['anthropic-beta'], 'interleaved-thinking-2025-05-14');

  const gem = JSON.parse(await dispatch(client, rpc('tools/call', {
    name: 'generate_content',
    arguments: {
      model: 'gemini-2.5',
      contents: [{ role: 'user', parts: [{ text: 'Call lookup' }] }],
      tools: [{ functionDeclarations: [{ name: 'lookup' }] }],
      toolConfig: { functionCallingConfig: { mode: 'AUTO' } },
    },
  })));
  assert.equal(JSON.parse(gem.result.content[0].text).candidates[0].finishReason, 'STOP');
});

test('video generation, estimation, waiting, diagnostics, and result downloads work end-to-end', async () => {
  let jobPolls = 0;
  const savedFiles = new Map();
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    sleep: async () => {},
    writeBinaryFile: async (path, bytes) => {
      savedFiles.set(path, bytes);
      return `/abs/${path}`;
    },
    fetch: async (url, init) => {
      if (url === 'https://niu.io/v1/video/models') {
        return json({ object: 'list', data: [{ id: 'seedance-v1', object: 'video.model', mode: 'customer' }] });
      }
      if (url === 'https://niu.io/v1/video/estimate') {
        const body = JSON.parse(init.body);
        assert.equal(body.model, 'seedance-v1');
        assert.equal(body.duration, 5);
        assert.equal(body.resolution, '720p');
        return json({
          object: 'video.estimate',
          model: 'seedance-v1',
          estimate: { meter: 'video_tokens', amount_nanos: '250000000' },
        });
      }
      if (url === 'https://niu.io/v1/video/jobs' && init.method === 'POST') {
        assert.equal(init.headers['idempotency-key'], 'vid-idem-1');
        return json({ id: SAMPLE_UUID, object: 'video.job', model: 'seedance-v1', status: 'queued' });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}` && init.method === 'GET') {
        return json({ id: SAMPLE_UUID, object: 'video.job', model: 'seedance-v1', status: 'queued' });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/refresh` && init.method === 'POST') {
        jobPolls += 1;
        return json({
          id: SAMPLE_UUID,
          object: 'video.job',
          model: 'seedance-v1',
          status: jobPolls >= 2 ? 'succeeded' : 'running',
        });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/billing`) {
        return json({ mode: 'customer', state: 'settled', currency: 'USD', charge_nanos: '250000000' });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/timings`) {
        return json({ data: [{ phase: 'submission', elapsed_ms: 120, outcome: 'received' }], has_more: false });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/observations`) {
        return json({ data: [{ status: 'succeeded' }], has_more: false });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/results` && init.method === 'GET') {
        return json({ video: 'available', last_frame: 'available' });
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/results/video` && init.method === 'GET') {
        return {
          ok: true,
          status: 200,
          headers: headerMap({ 'content-type': 'video/mp4' }),
          text: async () => '',
          arrayBuffer: async () => new Uint8Array([0x00, 0x00, 0x00, 0x18]).buffer,
        };
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/results/last_frame` && init.method === 'GET') {
        return {
          ok: true,
          status: 200,
          headers: headerMap({ 'content-type': 'image/png' }),
          text: async () => '',
          arrayBuffer: async () => new Uint8Array([0x89, 0x50, 0x4e, 0x47]).buffer,
        };
      }
      if (url === `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/results` && init.method === 'DELETE') {
        return json({ deleted: true });
      }
      throw new Error(`Unexpected video URL: ${init.method} ${url}`);
    },
  };

  const estimate = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'estimate_video',
        arguments: { model: 'seedance-v1', prompt: 'Ocean waves at dusk', duration_seconds: 5, resolution: '720p' },
      }),
    ),
  );
  assert.equal(JSON.parse(estimate.result.content[0].text).estimate.amount_nanos, '250000000');

  const created = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_video_job',
        arguments: {
          model: 'seedance-v1',
          prompt: 'Ocean waves at dusk',
          idempotency_key: 'vid-idem-1',
          wait: true,
          interval_ms: 1000,
        },
      }),
    ),
  );
  assert.equal(JSON.parse(created.result.content[0].text).status, 'succeeded');
  assert.equal(jobPolls, 2);

  const bundled = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'get_video_job',
        arguments: { id: SAMPLE_UUID, include_billing: true, include_timings: true, include_results: true },
      }),
    ),
  );
  const bundledData = JSON.parse(bundled.result.content[0].text);
  assert.equal(bundledData.billing.charge_nanos, '250000000');
  assert.equal(bundledData.results.video, 'available');

  const videoDownload = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: 'out.mp4' },
      }),
    ),
  );
  const dlSummary = JSON.parse(videoDownload.result.content[0].text);
  assert.equal(dlSummary.saved_to, '/abs/out.mp4');
  assert.equal(dlSummary.bytes, 4);
  assert.equal(savedFiles.get('out.mp4').byteLength, 4);

  const frameDownload = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'last_frame' },
      }),
    ),
  );
  assert.equal(frameDownload.result.content.length, 2);
  assert.equal(frameDownload.result.content[1].type, 'image');
  assert.equal(frameDownload.result.content[1].mimeType, 'image/png');
});

test('media capabilities, asset groups, assets, operations, verification sessions, and image ingestions work', async () => {
  const calls = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      calls.push({ url, method: init.method, headers: init.headers });
      return json({ ok: true, url, method: init.method });
    },
  };

  await dispatch(client, rpc('tools/call', { name: 'list_media_capabilities', arguments: { model: 'seedance-v1' } }));
  await dispatch(
    client,
    rpc('tools/call', {
      name: 'media_asset_groups',
      arguments: { action: 'create', model: 'seedance-v1', name: 'Cast', idempotency_key: SAMPLE_UUID },
    }),
  );
  await dispatch(
    client,
    rpc('tools/call', {
      name: 'media_assets',
      arguments: {
        action: 'create',
        model: 'seedance-v1',
        group_id: SAMPLE_UUID,
        url: 'https://example.com/photo.png',
        kind: 'image',
        idempotency_key: SAMPLE_UUID_2,
      },
    }),
  );
  await dispatch(
    client,
    rpc('tools/call', {
      name: 'media_asset_operations',
      arguments: {
        action: 'prepare',
        model: 'seedance-v1',
        idempotency_key: SAMPLE_UUID_3,
        operation: { action: 'create_group', name: 'Prepared' },
      },
    }),
  );
  await dispatch(
    client,
    rpc('tools/call', {
      name: 'media_verification_sessions',
      arguments: { action: 'link', model: 'seedance-v1', id: SAMPLE_UUID },
    }),
  );
  await dispatch(
    client,
    rpc('tools/call', {
      name: 'media_image_ingestions',
      arguments: { action: 'prepare_source', image: 'data:image/png;base64,iVBORw0KGgo=', valid_for_seconds: 300 },
    }),
  );

  assert.equal(calls.length, 6);
  assert.equal(calls[0].url, 'https://niu.io/v1/media/capabilities?model=seedance-v1');
  assert.equal(calls[1].url, 'https://niu.io/v1/media/groups');
  assert.equal(calls[1].headers['idempotency-key'], SAMPLE_UUID);
  assert.equal(calls[2].url, 'https://niu.io/v1/media/assets');
  assert.equal(calls[3].url, 'https://niu.io/v1/media/operations/prepare');
  assert.equal(calls[4].url, `https://niu.io/v1/media/verifications/${SAMPLE_UUID}/link?model=seedance-v1`);
  assert.equal(calls[5].url, 'https://niu.io/v1/media/image-sources');
});

test('resources and prompts are exposed over MCP JSON-RPC', async () => {
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url) => {
      if (url === 'https://niu.io/v1/key') return json({ data: { label: 'dev-key' } });
      if (url === `https://niu.io/v1/generations/${SAMPLE_UUID}`) return json({ data: { id: SAMPLE_UUID } });
      return json({});
    },
  };

  assert.equal(toolDefinitions.length, 58);
  assert.ok(coreToolDefinitions.length <= 16, `expected <= 16 core tools, got ${coreToolDefinitions.length}`);
  assert.equal(coreToolDefinitions.length, 16);
  assert.ok(toolDefinitions.some((tool) => tool.name === 'create_image'));
  assert.ok(toolDefinitions.some((tool) => tool.name === 'create_systemone'));
  assert.ok(coreToolDefinitions.some((tool) => tool.name === 'connect_guide'));
  assert.ok(coreToolDefinitions.some((tool) => tool.name === 'get_credits'));
  assert.equal(resourceDefinitions.length, 8);
  assert.ok(resourceDefinitions.some((r) => r.uri === 'niu://credits'));
  assert.equal(resourceTemplates.length, 2);
  assert.equal(promptDefinitions.length, 4);

  const listedResources = JSON.parse(await dispatch(client, rpc('resources/list', {})));
  assert.equal(listedResources.result.resources.length, 8);

  const readKey = JSON.parse(await dispatch(client, rpc('resources/read', { uri: 'niu://key' })));
  assert.equal(JSON.parse(readKey.result.contents[0].text).data.label, 'dev-key');

  const readGen = JSON.parse(
    await dispatch(client, rpc('resources/read', { uri: `niu://generations/${SAMPLE_UUID}` })),
  );
  assert.equal(JSON.parse(readGen.result.contents[0].text).data.id, SAMPLE_UUID);

  const listedPrompts = JSON.parse(await dispatch(client, rpc('prompts/list', {})));
  assert.equal(listedPrompts.result.prompts.length, 4);

  const gotPrompt = JSON.parse(
    await dispatch(
      client,
      rpc('prompts/get', {
        name: 'compare_models',
        arguments: { models: 'fast,reasoner', prompt: 'Check concurrency bug' },
      }),
    ),
  );
  assert.match(gotPrompt.result.messages[0].content.text, /\["fast","reasoner"\]/);
});

test('list_recent_requests queries GET /v1/generations with filters and rejects invalid arguments', async () => {
  const seen = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      seen.push({ url, method: init.method });
      return json({
        data: [{ id: SAMPLE_UUID, operation_id: SAMPLE_UUID, model: 'fast', execution: 'confirmed_completed' }],
        has_more: false,
        next_after: null,
      });
    },
  };
  const listed = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'list_recent_requests',
        arguments: { limit: 5, model: 'fast', status: 'confirmed_completed', operation_id: SAMPLE_UUID },
      }),
    ),
  );
  assert.equal(listed.result.isError, undefined);
  assert.equal(JSON.parse(listed.result.content[0].text).data[0].id, SAMPLE_UUID);
  assert.equal(
    seen[0].url,
    `https://niu.io/v1/generations?limit=5&model=fast&status=confirmed_completed&operation_id=${SAMPLE_UUID}`,
  );
  assert.equal(seen[0].method, 'GET');

  const badLimit = JSON.parse(
    await dispatch(client, rpc('tools/call', { name: 'list_recent_requests', arguments: { limit: 500 } })),
  );
  assert.equal(badLimit.result.isError, true);
  assert.match(badLimit.result.content[0].text, /limit must be an integer between 1 and 50/);
});

test('a gateway error stays a tool error and does not include an unstructured body', async () => {
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async () => ({
      ok: false,
      status: 401,
      text: async () => JSON.stringify({ error: { message: 'Invalid API key' }, secret: 'nope' }),
    }),
  };
  const response = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'list_models' })));
  assert.equal(response.result.isError, true);
  assert.equal(response.result.content[0].text, 'Invalid API key');
});

test('stdio serves initialize, resources, and a hosted completion with binary file saving', async () => {
  const tempDir = mkdtempSync(join(tmpdir(), 'niu-mcp-test-'));
  const outsideDir = mkdtempSync(join(tmpdir(), 'niu-mcp-outside-'));
  const targetVideoPath = join(tempDir, 'clip.mp4');
  const symlinkEscapeDir = join(tempDir, 'escape-link');
  symlinkSync(outsideDir, symlinkEscapeDir);
  const gateway = await listen((request, response) => {
    if (request.url === '/v1/chat/completions') {
      response.end(
        JSON.stringify({
          model: 'fast',
          choices: [{ message: { role: 'assistant', content: 'Ready' }, finish_reason: 'stop' }],
          usage: { prompt_tokens: 1, completion_tokens: 1 },
        }),
      );
      return;
    }
    if (request.url === `/v1/video/jobs/${SAMPLE_UUID}/results/video`) {
      response.setHeader('content-type', 'video/mp4');
      response.end(Buffer.from([0xde, 0xad, 0xbe, 0xef]));
      return;
    }
    response.statusCode = 404;
    response.end();
  });
  try {
    const child = spawn(process.execPath, [fileURLToPath(new URL('../bin/niu-mcp.mjs', import.meta.url))], {
      env: {
        ...process.env,
        NIU_API_KEY: 'secret',
        NIU_BASE_URL: `${gateway.url}/v1`,
        NIU_MCP_OUTPUT_DIR: tempDir,
      },
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    const nextLine = readLines(child.stdout);
    child.stdin.write(`${rpc('initialize', { protocolVersion: '2025-03-26' })}\n`);
    const initialized = JSON.parse(await nextLine());
    const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
    assert.equal(initialized.result.serverInfo.name, 'niu');
    assert.equal(initialized.result.serverInfo.version, pkg.version);
    assert.equal(initialized.result.protocolVersion, '2025-03-26');
    assert.ok(initialized.result.capabilities.tools);
    assert.ok(initialized.result.capabilities.resources);
    assert.ok(initialized.result.capabilities.prompts);

    child.stdin.write(
      `${rpc('tools/call', {
        name: 'create_chat_completion',
        arguments: { model: 'fast', messages: [{ role: 'user', content: 'Hi' }] },
      })}\n`,
    );
    const completion = JSON.parse(await nextLine());
    assert.equal(JSON.parse(completion.result.content[0].text).choices[0].message.content, 'Ready');

    child.stdin.write(
      `${rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: targetVideoPath },
      })}\n`,
    );
    const downloaded = JSON.parse(await nextLine());
    assert.equal(JSON.parse(downloaded.result.content[0].text).bytes, 4);
    assert.deepEqual([...readFileSync(targetVideoPath)], [0xde, 0xad, 0xbe, 0xef]);

    // Refuse overwriting an existing file
    child.stdin.write(
      `${rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: targetVideoPath },
      })}\n`,
    );
    const overwriteAttempt = JSON.parse(await nextLine());
    assert.equal(overwriteAttempt.result.isError, true);

    // Refuse escaping output directory via symlink
    child.stdin.write(
      `${rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: join(symlinkEscapeDir, 'pwn.mp4') },
      })}\n`,
    );
    const symlinkAttempt = JSON.parse(await nextLine());
    assert.equal(symlinkAttempt.result.isError, true);

    // Refuse writing outside NIU_MCP_OUTPUT_DIR
    child.stdin.write(
      `${rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: join(outsideDir, 'outside.mp4') },
      })}\n`,
    );
    const outsideAttempt = JSON.parse(await nextLine());
    assert.equal(outsideAttempt.result.isError, true);

    // Refuse non-media extension
    child.stdin.write(
      `${rpc('tools/call', {
        name: 'download_video_result',
        arguments: { id: SAMPLE_UUID, kind: 'video', output_path: join(tempDir, 'payload.sh') },
      })}\n`,
    );
    const badExtAttempt = JSON.parse(await nextLine());
    assert.equal(badExtAttempt.result.isError, true);

    child.stdin.end();
    await new Promise((resolve) => child.once('exit', resolve));
  } finally {
    await gateway.close();
    rmSync(tempDir, { recursive: true, force: true });
    rmSync(outsideDir, { recursive: true, force: true });
  }
});

test('get_video_job_diagnostics sends after 64-char hex cursor and rejects before or invalid cursors', async () => {
  const validCursor = 'a1'.repeat(32);
  const seenUrls = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url) => {
      seenUrls.push(url);
      return json({ data: [], next_cursor: null });
    },
  };

  const diagTool = toolDefinitions.find((t) => t.name === 'get_video_job_diagnostics');
  assert.ok(diagTool);
  assert.equal(diagTool.inputSchema.properties.before, undefined);
  assert.deepEqual(diagTool.inputSchema.properties.after, {
    type: 'string',
    pattern: '^[0-9a-fA-F]{64}$',
  });

  const okResp = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'get_video_job_diagnostics',
        arguments: {
          id: SAMPLE_UUID,
          include_timings: false,
          include_observations: true,
          after: validCursor,
          limit: 25,
        },
      }),
    ),
  );
  assert.equal(okResp.result.isError, undefined);
  assert.deepEqual(seenUrls, [
    `https://niu.io/v1/video/jobs/${SAMPLE_UUID}/observations?after=${validCursor}&limit=25`,
  ]);

  const legacyBefore = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'get_video_job_diagnostics',
        arguments: { id: SAMPLE_UUID, before: SAMPLE_UUID_2 },
      }),
    ),
  );
  assert.equal(legacyBefore.result.isError, true);
  assert.match(legacyBefore.result.content[0].text, /get_video_job_diagnostics does not accept before/);

  const invalidAfter = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'get_video_job_diagnostics',
        arguments: { id: SAMPLE_UUID, include_timings: false, after: SAMPLE_UUID_2 },
      }),
    ),
  );
  assert.equal(invalidAfter.result.isError, true);
  assert.match(invalidAfter.result.content[0].text, /64-character hex/);
});

test('start dispatches stdio JSON-RPC requests concurrently without head-of-line blocking', async () => {
  let releaseSlow;
  const slowGate = new Promise((resolve) => {
    releaseSlow = resolve;
  });
  const responses = [];
  async function* generateLines() {
    yield JSON.stringify({
      jsonrpc: '2.0',
      id: 'slow-1',
      method: 'tools/call',
      params: { name: 'list_models' },
    });
    yield JSON.stringify({
      jsonrpc: '2.0',
      id: 'fast-2',
      method: 'ping',
    });
    // Wait until fast-2 has already completed before releasing slow-1
    while (!responses.some((r) => r.id === 'fast-2')) {
      await new Promise((r) => setTimeout(r, 5));
    }
    releaseSlow();
  }

  await start(
    [],
    { NIU_API_KEY: 'workspace-key', NIU_BASE_URL: 'https://niu.io/v1' },
    {
      hostedSource: readFileSync(new URL('../hosted/niu.io.json', import.meta.url), 'utf8'),
      lines: generateLines(),
      write(line) {
        responses.push(JSON.parse(line));
      },
      fetch: async () => {
        await slowGate;
        return json({ data: [{ id: 'fast' }] });
      },
    },
  );

  assert.deepEqual(
    responses.map((r) => r.id),
    ['fast-2', 'slow-1'],
  );
});

test('create_image posts to /images/generations, writes decoded binary when output_path is set, and returns image block inline otherwise', async () => {
  const pngBytes = Buffer.from('iVBORw0KGgo=', 'base64');
  const calls = [];
  const written = [];
  const responses = [];
  await start(
    [],
    { NIU_API_KEY: 'workspace-key', NIU_BASE_URL: 'https://niu.io/v1' },
    {
      hostedSource: readFileSync(new URL('../hosted/niu.io.json', import.meta.url), 'utf8'),
      lines: [
        rpc('tools/call', {
          name: 'create_image',
          arguments: {
            model: 'google/gemini-2.5-flash-image-preview',
            prompt: 'A minimalist neon lighthouse',
            size: '1024x1024',
            output_path: 'out/lighthouse.png',
          },
        }),
        rpc('tools/call', {
          name: 'create_image',
          arguments: {
            model: 'google/gemini-2.5-flash-image-preview',
            prompt: 'Inline preview test',
          },
        }),
      ],
      write(line) {
        responses.push(JSON.parse(line));
      },
      writeBinaryFile: async (path, bytes) => {
        written.push({ path, bytes: Buffer.from(bytes) });
        return `/abs/${path}`;
      },
      fetch: async (url, init) => {
        calls.push({ url: String(url), body: JSON.parse(String(init?.body ?? '{}')) });
        return json(
          {
            created: 1700000000,
            model: 'google/gemini-2.5-flash-image-preview',
            data: [{ b64_json: pngBytes.toString('base64'), revised_prompt: 'Neon lighthouse' }],
            usage: { input_tokens: 12, output_tokens: 1290, total_tokens: 1302 },
          },
          { 'x-niu-attempt-id': '11111111-1111-1111-1111-111111111111' },
        );
      },
    },
  );
  assert.equal(calls.length, 2);
  assert.equal(calls[0].url, 'https://niu.io/v1/images/generations');
  assert.equal(calls[0].body.size, '1024x1024');
  assert.equal(written.length, 1);
  assert.equal(written[0].path, 'out/lighthouse.png');
  assert.deepEqual(written[0].bytes, pngBytes);

  // First call wrote to disk and omitted inline image block by default
  assert.equal(responses[0].result.content.length, 1);
  const firstSummary = JSON.parse(responses[0].result.content[0].text);
  assert.equal(firstSummary.images[0].saved_to, '/abs/out/lighthouse.png');
  assert.equal(firstSummary.attempt_id, '11111111-1111-1111-1111-111111111111');

  // Second call had no output_path, so it returned summary + inline MCP image block
  assert.equal(responses[1].result.content.length, 2);
  assert.equal(responses[1].result.content[1].type, 'image');
  assert.equal(responses[1].result.content[1].data, pngBytes.toString('base64'));
});

test('getPublicBranding / niu://branding hits /api/v1/public/branding via gatewayOriginBase without sending auth', async () => {
  const seen = [];
  const client = {
    baseURL: 'https://niu.io/niu/v1',
    apiKey: 'secret-key',
    fetch: async (url, init) => {
      seen.push({ url, method: init.method, headers: init.headers });
      return json({
        data: { revision: '3', settings: { display_name: 'Niu', default_appearance: 'system', light: {}, dark: {} } },
      });
    },
  };
  const resp = JSON.parse(await dispatch(client, rpc('resources/read', { uri: 'niu://branding' })));
  assert.equal(resp.error, undefined);
  assert.equal(seen.length, 1);
  assert.equal(seen[0].url, 'https://niu.io/niu/api/v1/public/branding');
  assert.equal(seen[0].headers.authorization, undefined);
  assert.equal(seen[0].headers['x-niu-api-key'], undefined);
  assert.equal(JSON.parse(resp.result.contents[0].text).data.settings.display_name, 'Niu');
});

test('multimodal payloads >1 MiB pass cleanly across chat, compare, responses, messages, and generate_content', async () => {
  const largeBase64 = 'A'.repeat(1_500_000);
  const seen = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      seen.push({ url, length: init.body.length });
      return json({
        id: 'ok',
        model: 'vision-1',
        choices: [{ index: 0, message: { role: 'assistant', content: 'seen' }, finish_reason: 'stop' }],
        output: [{ type: 'message', role: 'assistant', content: [{ type: 'output_text', text: 'seen' }] }],
        content: [{ type: 'text', text: 'seen' }],
        candidates: [{ index: 0, content: { role: 'model', parts: [{ text: 'seen' }] }, finishReason: 'STOP' }],
        modelVersion: 'gemini-2.5',
      });
    },
  };

  for (const [name, args] of [
    ['create_chat_completion', { model: 'vision-1', messages: [{ role: 'user', content: [{ type: 'image_url', image_url: { url: `data:image/png;base64,${largeBase64}` } }] }] }],
    ['compare_models', { models: ['vision-1'], messages: [{ role: 'user', content: largeBase64 }] }],
    ['create_response', { model: 'vision-1', input: [{ role: 'user', content: [{ type: 'input_image', image_url: `data:image/png;base64,${largeBase64}` }] }] }],
    ['create_message', { model: 'claude-sonnet', max_tokens: 128, messages: [{ role: 'user', content: [{ type: 'document', source: { type: 'base64', media_type: 'application/pdf', data: largeBase64 } }] }] }],
    ['generate_content', { model: 'gemini-2.5', contents: [{ role: 'user', parts: [{ inlineData: { mimeType: 'image/png', data: largeBase64 } }] }] }],
  ]) {
    const res = JSON.parse(await dispatch(client, rpc('tools/call', { name, arguments: args })));
    assert.equal(res.result.isError, undefined, `${name} failed: ${JSON.stringify(res.result)}`);
  }
  assert.equal(seen.length, 5);
  assert.ok(seen.every((entry) => entry.length > 1_500_000));
});

test('create_chat_completion and compare_models pass through OpenAI/OpenRouter fields and merge extra_body cleanly', async () => {
  const bodies = [];
  const headersSeen = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (_url, init) => {
      bodies.push(JSON.parse(init.body));
      headersSeen.push(init.headers);
      return json({
        id: 'chat_1',
        model: JSON.parse(init.body).model,
        choices: [{ index: 0, message: { role: 'assistant', content: 'ok' }, finish_reason: 'stop' }],
      });
    },
  };

  const chatRes = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_chat_completion',
        arguments: {
          model: 'openai/gpt-5',
          messages: [{ role: 'user', content: 'Analyze' }],
          reasoning_effort: 'high',
          provider: { order: ['OpenAI'], allow_fallbacks: false },
          transforms: ['middle-out'],
          metadata: { env: 'prod' },
          logprobs: true,
          top_logprobs: 3,
          n: 1,
          modalities: ['text'],
          plugins: [{ id: 'web', max_results: 3 }],
          extra_body: { route: 'fallback', min_p: 0.05 },
          log_payloads: false,
          task_id: 'passthrough-test',
        },
      }),
    ),
  );
  assert.equal(chatRes.result.isError, undefined, JSON.stringify(chatRes.result));
  assert.equal(bodies[0].reasoning_effort, 'high');
  assert.deepEqual(bodies[0].provider, { order: ['OpenAI'], allow_fallbacks: false });
  assert.deepEqual(bodies[0].transforms, ['middle-out']);
  assert.deepEqual(bodies[0].metadata, { env: 'prod' });
  assert.equal(bodies[0].logprobs, true);
  assert.equal(bodies[0].top_logprobs, 3);
  assert.equal(bodies[0].n, 1);
  assert.deepEqual(bodies[0].modalities, ['text']);
  assert.deepEqual(bodies[0].plugins, [{ id: 'web', max_results: 3 }]);
  assert.equal(bodies[0].route, 'fallback');
  assert.equal(bodies[0].min_p, 0.05);
  assert.equal(bodies[0].extra_body, undefined);
  assert.equal(bodies[0].log_payloads, undefined);
  assert.equal(bodies[0].task_id, undefined);
  assert.equal(headersSeen[0]['x-niu-log-payloads'], 'false');
  assert.equal(headersSeen[0]['x-niu-task-id'], 'passthrough-test');

  const cmpRes = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'compare_models',
        arguments: {
          models: ['openai/gpt-5'],
          messages: [{ role: 'user', content: 'Compare' }],
          provider: { sort: 'latency' },
          extra_body: { transforms: ['middle-out'] },
        },
      }),
    ),
  );
  assert.equal(cmpRes.result.isError, undefined);
  assert.deepEqual(bodies[1].provider, { sort: 'latency' });
  assert.deepEqual(bodies[1].transforms, ['middle-out']);

  // Reject stream: true
  const streamErr = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_chat_completion',
        arguments: { model: 'openai/gpt-5', messages: [{ role: 'user', content: 'hi' }], stream: true },
      }),
    ),
  );
  assert.equal(streamErr.result.isError, true);
  assert.match(streamErr.result.content[0].text, /stream=true/);
});

test('lean default core toolset exposes <= 16 tools while NIU_MCP_TOOLSETS and --toolsets opt into Tier-2 and all tools', async () => {
  assert.deepEqual(parseToolsets(undefined), ['core']);
  assert.deepEqual(parseToolsets(''), ['core']);
  assert.deepEqual(parseToolsets('all'), [...ALL_TOOLSET_GROUPS]);
  assert.deepEqual(parseToolsets('core,video'), ['core', 'video']);
  assert.deepEqual(parseToolsets('core,routing'), ['core', 'pools']);
  assert.deepEqual(parseToolsets('pools,routing'), ['pools']);
  assert.throws(() => parseToolsets('core,unknown_group'), /Unknown toolset/);

  const defaultConfig = resolveConfig({ NIU_API_KEY: 'k', NIU_BASE_URL: 'https://niu.io/v1' }, []);
  assert.deepEqual(defaultConfig.toolsets, ['core']);

  const envAllConfig = resolveConfig(
    { NIU_API_KEY: 'k', NIU_BASE_URL: 'https://niu.io/v1', NIU_MCP_TOOLSETS: 'all' },
    [],
  );
  assert.deepEqual(envAllConfig.toolsets, [...ALL_TOOLSET_GROUPS]);

  const cliOverrideConfig = resolveConfig(
    { NIU_API_KEY: 'k', NIU_BASE_URL: 'https://niu.io/v1', NIU_MCP_TOOLSETS: 'core' },
    ['--toolsets=all'],
  );
  assert.deepEqual(cliOverrideConfig.toolsets, [...ALL_TOOLSET_GROUPS]);

  const cliSpaceConfig = resolveConfig(
    { NIU_API_KEY: 'k', NIU_BASE_URL: 'https://niu.io/v1' },
    ['--toolsets', 'core,video'],
  );
  assert.deepEqual(cliSpaceConfig.toolsets, ['core', 'video']);

  // Default tools/list exposes only lean core set (16 tools)
  const coreClient = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async () => json({}),
  };
  const listedDefault = JSON.parse(await dispatch(coreClient, rpc('tools/list', {})));
  const defaultNames = listedDefault.result.tools.map((t) => t.name);
  assert.ok(defaultNames.length <= 16, `expected <= 16 tools by default, got ${defaultNames.length}`);
  assert.equal(defaultNames.length, 16);
  for (const required of [
    'connect_guide',
    'list_profiles',
    'switch_profile',
    'inspect_key',
    'get_credits',
    'list_models',
    'list_catalog_models',
    'create_chat_completion',
    'compare_models',
    'list_recent_requests',
    'generate_content',
    'create_image',
    'get_generation',
    'list_pools',
    'get_pool',
    'set_pool',
  ]) {
    assert.ok(defaultNames.includes(required), `missing core tool ${required}`);
  }
  assert.equal(defaultNames.includes('create_video_job'), false);
  assert.equal(defaultNames.includes('media_asset_groups'), false);
  assert.equal(defaultNames.includes('list_evaluations'), false);
  assert.equal(defaultNames.includes('list_event_subscriptions'), false);

  // toolsets: all exposes full catalog (58 tools)
  const allClient = { ...coreClient, toolsets: ALL_TOOLSET_GROUPS };
  const listedAll = JSON.parse(await dispatch(allClient, rpc('tools/list', {})));
  assert.equal(listedAll.result.tools.length, 58);
  assert.equal(getToolDefinitions(['core', 'video']).length, 28);
});

test('create_systemone validates typed question objects, rejects bare strings, and forwards TypeSafe headers', async () => {
  const calls = [];
  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url, init) => {
      calls.push({ url, method: init.method, headers: init.headers, body: JSON.parse(init.body) });
      return json({
        model: 'typesafe/jev-1.14',
        answers: { is_ok: { type: 'noul', answer: true } },
        usage: { prompt_tokens: 18, completion_tokens: 4 },
      });
    },
  };

  const bareErr = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_systemone',
        arguments: {
          model: 'typesafe/jev-1.14',
          state: 'hello',
          questions: { is_ok: 'Is it ok?' },
        },
      }),
    ),
  );
  assert.equal(bareErr.result.isError, true);
  assert.equal(calls.length, 0);

  const ok = JSON.parse(
    await dispatch(
      client,
      rpc('tools/call', {
        name: 'create_systemone',
        arguments: {
          model: 'typesafe/jev-1.14',
          state: { ticket: 'duplicate charge' },
          questions: {
            is_ok: { type: 'noul', instructions: 'Is the state non-empty?' },
            tier: { type: 'choice', criteria: { billing: 'Billing', tech: 'Tech' } },
            risk: { type: 'score', criteria: ['low', 'high'] },
          },
          danger_zone_images: true,
          danger_zone_long_context: '1',
        },
      }),
    ),
  );
  assert.equal(ok.result.isError, undefined);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, 'https://niu.io/v1/systemone');
  assert.equal(calls[0].headers['TypeSafe-Danger-Zone-Images'], 'true');
  assert.equal(calls[0].headers['TypeSafe-Danger-Zone-Long-Context'], '1');
  assert.equal(calls[0].body.questions.is_ok.type, 'noul');
});

test('get_credits, niu://credits, inspect_key, models, and generations provide human-readable pricing, balances, and charge labels', async () => {
  assert.equal(formatNanosToDecimal('0'), '0.00');
  assert.equal(formatNanosToDecimal('12500000000'), '12.50');
  assert.equal(formatNanosToDecimal('1200'), '0.0000012');
  assert.equal(formatNanosToDecimal('-500000000'), '-0.50');

  const client = {
    baseURL: 'https://niu.io/v1',
    apiKey: 'workspace-key',
    fetch: async (url) => {
      if (url === 'https://niu.io/v1/credits') {
        return json({
          data: [
            {
              currency: 'USD',
              balance_nanos: '12500000000',
              reserved_nanos: '500000000',
              available_nanos: '12000000000',
              credit_limit_nanos: '0',
              unlimited_credit: false,
              warning_threshold_nanos: '1000000000',
              low_balance: false,
              posted_credit_exhausted: false,
            },
            {
              currency: 'CNY',
              balance_nanos: '0',
              reserved_nanos: '0',
              available_nanos: '0',
              credit_limit_nanos: '0',
              unlimited_credit: true,
              warning_threshold_nanos: null,
              low_balance: false,
              posted_credit_exhausted: false,
            },
          ],
        });
      }
      if (url === 'https://niu.io/v1/key') {
        return json({
          data: {
            label: 'coding-agent-key',
            workspace: 'main-ws',
            organization: 'acme',
            invocation_allowed: true,
            allowed_models: ['openai/gpt-5', 'anthropic/claude-sonnet-4'],
            spending_limits: [
              { currency: 'USD', limit_nanos: '50000000000', committed_nanos: '2500000000', remaining_nanos: '47500000000' },
            ],
          },
        });
      }
      if (url === 'https://niu.io/v1/models') {
        return json({
          object: 'list',
          data: [
            {
              id: 'openai/gpt-5',
              callable: true,
              customer_pricing: {
                currency: 'USD',
                unit: 'nanounits_per_million_tokens',
                prompt_rate: '2500000000',
                completion_rate: '10000000000',
                cached_prompt_rate: '250000000',
                request_fee_nanos: '0',
                minimum_charge_nanos: '0',
              },
            },
            { id: 'anthropic/claude-sonnet-4', callable: true, customer_pricing: null },
          ],
        });
      }
      if (url === 'https://niu.io/catalog/v1/models') {
        return json({
          object: 'list',
          data: [
            {
              id: 'openai/gpt-5',
              customer_pricing: {
                currency: 'USD',
                unit: 'nanounits_per_million_tokens',
                prompt_rate: '2500000000',
                completion_rate: '10000000000',
              },
            },
          ],
        });
      }
      if (url === `https://niu.io/v1/generations/${SAMPLE_UUID}`) {
        return json({
          data: {
            id: SAMPLE_UUID,
            model: 'openai/gpt-5',
            customer_charge: { status: 'owner_funded', currency: null, amount_nanos: null },
          },
        });
      }
      if (url.startsWith('https://niu.io/v1/generations')) {
        return json({
          data: [
            {
              id: SAMPLE_UUID,
              model: 'openai/gpt-5',
              customer_charge: { status: 'charged', currency: 'USD', amount_nanos: '1200' },
            },
            {
              id: SAMPLE_UUID_2,
              model: 'internal/local-llm',
              customer_charge: { status: 'owner_funded', currency: null, amount_nanos: null },
            },
          ],
          has_more: false,
          next_after: null,
        });
      }
      throw new Error(`Unexpected URL: ${url}`);
    },
  };

  // get_credits tool
  const creditsTool = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'get_credits', arguments: {} })));
  assert.equal(creditsTool.result.isError, undefined);
  const creditsData = JSON.parse(creditsTool.result.content[0].text).data;
  assert.equal(creditsData[0].available_balance, '12.00');
  assert.equal(creditsData[0].ledger_balance, '12.50');
  assert.equal(creditsData[0].reserved_balance, '0.50');
  assert.equal(creditsData[0].credit_limit, '0.00');
  assert.equal(creditsData[0].available_nanos, '12000000000');
  assert.equal(creditsData[1].credit_limit, 'unlimited');

  // niu://credits resource
  const creditsRes = JSON.parse(await dispatch(client, rpc('resources/read', { uri: 'niu://credits' })));
  assert.equal(JSON.parse(creditsRes.result.contents[0].text).data[0].available_balance, '12.00');

  // inspect_key includes summary + credits + human-readable spending limits
  const keyResp = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'inspect_key', arguments: {} })));
  const keyPayload = JSON.parse(keyResp.result.content[0].text);
  assert.equal(keyPayload.data.label, 'coding-agent-key');
  assert.equal(keyPayload.data.spending_limits[0].limit, '50.00');
  assert.equal(keyPayload.data.spending_limits[0].remaining, '47.50');
  assert.equal(keyPayload.summary.key_label, 'coding-agent-key');
  assert.equal(keyPayload.summary.workspace, 'main-ws');
  assert.equal(keyPayload.summary.organization, 'acme');
  assert.equal(keyPayload.summary.currency, 'USD');
  assert.equal(keyPayload.summary.balance, '12.00');
  assert.equal(keyPayload.summary.callable_model_count, 2);

  // list_models and list_catalog_models include prompt_per_million & completion_per_million
  const modelsResp = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'list_models', arguments: {} })));
  const gpt5Pricing = JSON.parse(modelsResp.result.content[0].text).data[0].customer_pricing;
  assert.equal(gpt5Pricing.prompt_per_million, '2.50');
  assert.equal(gpt5Pricing.completion_per_million, '10.00');
  assert.equal(gpt5Pricing.cached_prompt_per_million, '0.25');
  assert.equal(gpt5Pricing.cached_prompt_rate_source, 'explicit');
  assert.equal(gpt5Pricing.prompt_rate, '2500000000');

  const catalogResp = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'list_catalog_models', arguments: {} })));
  const catalogPricing = JSON.parse(catalogResp.result.content[0].text).data[0].customer_pricing;
  assert.equal(catalogPricing.prompt_per_million, '2.50');
  assert.equal(catalogPricing.completion_per_million, '10.00');
  assert.equal(catalogPricing.cached_prompt_per_million, '2.50');
  assert.equal(catalogPricing.cached_prompt_rate_source, 'inherits_prompt');
  assert.equal(catalogPricing.cache_write_prompt_per_million, '2.50');
  assert.equal(catalogPricing.cache_write_prompt_rate_source, 'inherits_prompt');
  assert.equal(catalogPricing.reasoning_completion_per_million, '10.00');
  assert.equal(catalogPricing.reasoning_completion_rate_source, 'inherits_completion');

  // get_generation and list_recent_requests label owner_funded clearly and format decimals
  const genResp = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'get_generation', arguments: { id: SAMPLE_UUID } })));
  const ownerCharge = JSON.parse(genResp.result.content[0].text).data.customer_charge;
  assert.equal(ownerCharge.status, 'owner_funded');
  assert.equal(ownerCharge.amount, null);
  assert.match(ownerCharge.display, /Owner-funded/i);

  const recentResp = JSON.parse(await dispatch(client, rpc('tools/call', { name: 'list_recent_requests', arguments: { limit: 10 } })));
  const recentItems = JSON.parse(recentResp.result.content[0].text).data;
  assert.equal(recentItems[0].customer_charge.amount, '0.0000012');
  assert.equal(recentItems[0].customer_charge.display, '0.0000012 USD');
  assert.match(recentItems[1].customer_charge.display, /Owner-funded/i);
});

function rpc(method, params) {
  return JSON.stringify({ jsonrpc: '2.0', id: 1, method, params });
}

function headerMap(entries = {}) {
  const lower = Object.fromEntries(Object.entries(entries).map(([k, v]) => [k.toLowerCase(), v]));
  return {
    get(name) {
      return lower[name.toLowerCase()] ?? null;
    },
  };
}

function json(body, headers = undefined) {
  return {
    ok: true,
    status: 200,
    ...(headers ? { headers: headerMap(headers) } : {}),
    text: async () => JSON.stringify(body),
  };
}

function readLines(stream) {
  let pending = '';
  const buffered = [];
  const waiters = [];
  stream.on('data', (chunk) => {
    pending += chunk.toString();
    let newline = pending.indexOf('\n');
    while (newline !== -1) {
      const line = pending.slice(0, newline);
      pending = pending.slice(newline + 1);
      const waiter = waiters.shift();
      if (waiter) waiter(line);
      else buffered.push(line);
      newline = pending.indexOf('\n');
    }
  });
  return () =>
    new Promise((resolve) => {
      if (buffered.length > 0) resolve(buffered.shift());
      else waiters.push(resolve);
    });
}

function listen(handler) {
  const server = createServer(handler);
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      resolve({
        url: `http://127.0.0.1:${address.port}`,
        close: () => new Promise((done) => server.close(() => done())),
      });
    });
  });
}

test('MCP package includes LICENSE, synced server version, and zero orphaned dist files', async () => {
  const { existsSync, readdirSync } = await import('node:fs');
  const { MCP_SERVER_VERSION } = await import('../dist/index.js');
  const pkgRoot = new URL('..', import.meta.url);
  const pkg = JSON.parse(readFileSync(new URL('package.json', pkgRoot), 'utf8'));
  assert.equal(MCP_SERVER_VERSION, pkg.version);
  assert.ok(pkg.files.includes('LICENSE'), 'package.json files must include LICENSE');
  assert.ok(existsSync(new URL('LICENSE', pkgRoot)), 'LICENSE file must exist in sdks/mcp');
  const srcModules = new Set(
    readdirSync(new URL('src', pkgRoot))
      .filter((name) => name.endsWith('.ts'))
      .map((name) => name.slice(0, -3)),
  );
  const distJsFiles = readdirSync(new URL('dist', pkgRoot)).filter((name) => name.endsWith('.js'));
  assert.ok(distJsFiles.length > 0);
  for (const file of distJsFiles) {
    const stem = file.slice(0, -3);
    assert.ok(srcModules.has(stem), `orphaned dist artifact without src/${stem}.ts: dist/${file}`);
  }
});
