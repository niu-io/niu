import { modelOutputLimit, modelProtocolSupport } from '@/features/models/generation-capabilities';
import type { Model } from '@/shell/dashboard-context';
import type { ProjectKey } from './api';

export type Target = 'curl' | 'openai' | 'openai-python' | 'anthropic' | 'gemini' | 'images' | 'claude' | 'codex' | 'cursor';
export type Protocol = 'chat' | 'messages' | 'responses' | 'gemini' | 'images' | 'embeddings' | 'discovery';
export type QuickStart = {
  model: string;
  kind: 'video' | 'chat';
  curlProtocol: Protocol;
  targets: Target[];
  outputLimit?: number;
};

export function quickStartForModel(model: Model, grants?: readonly string[]): QuickStart | null {
  if (model.callable !== true) return null;
  const capabilities = modelProtocolSupport(model);
  const allows = (protocol: string) => !grants || grants.includes(protocol);
  const chat = capabilities.chat && allows('chat');
  const gemini = capabilities.generateContent && allows('content');
  const messages = capabilities.messages && allows('messages');
  const responses = capabilities.responses && allows('responses');
  // The gateway authorizes /images/generations under the chat grant.
  const images = capabilities.images && allows('chat');
  const embeddings = capabilities.embeddings && allows('embeddings');
  const targets: Target[] = ['curl'];
  let curlProtocol: Protocol;
  if (chat) curlProtocol = 'chat';
  else if (gemini) curlProtocol = 'gemini';
  else if (messages) curlProtocol = 'messages';
  else if (responses) curlProtocol = 'responses';
  else if (images) curlProtocol = 'images';
  else if (embeddings) curlProtocol = 'embeddings';
  else if (capabilities.video && allows('video')) {
    return { kind: 'video', model: model.id, targets, curlProtocol: 'discovery' };
  } else return null;

  if (chat) targets.push('openai', 'openai-python');
  if (messages) targets.push('anthropic', 'claude');
  if (gemini) targets.push('gemini');
  if (responses) targets.push('codex');
  if (images && curlProtocol !== 'images') targets.push('images');
  if (chat) targets.push('cursor');
  return { kind: 'chat', model: model.id, targets, curlProtocol, outputLimit: modelOutputLimit(model) };
}

export function quickStartForKey(models: readonly Model[], key?: ProjectKey): QuickStart | null {
  if (!key || key.revoked || key.expired || key.invocation_allowed !== true) return null;
  const all = key.allowed_models.includes('*');
  for (const model of models) {
    if (!all && !key.allowed_models.includes(model.id)) continue;
    const result = quickStartForModel(model, key.invocation_protocols ?? []);
    if (result) return result;
  }
  return null;
}

function quote(value: string) {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

function curl(url: string, body?: unknown, auth = 'Authorization: Bearer', extra?: string) {
  return [
    `curl --fail-with-body ${quote(url)}`,
    `  -H "${auth} \${NIU_API_KEY:?Set NIU_API_KEY}"`,
    ...(extra ? [`  -H ${quote(extra)}`] : []),
    ...(body ? ['  -H "Content-Type: application/json"', `  -d ${quote(JSON.stringify(body))}`] : []),
  ].join(' \\\n');
}

function curlExample(base: string, model: string, protocol: Protocol, tokens = 64) {
  const origin = base.replace(/\/v1(?:beta)?$/, '');
  const messages = [{ role: 'user', content: 'Hello' }];
  if (!model) return curl(`${base}/models`);
  switch (protocol) {
    case 'discovery':
      return curl(`${base}/models`);
    case 'gemini':
      return curl(`${origin}/v1beta/models/${model.split('/').map(encodeURIComponent).join('/')}:generateContent`,
        { contents: [{ role: 'user', parts: [{ text: 'Hello' }] }], generationConfig: { maxOutputTokens: tokens } },
        'x-goog-api-key:');
    case 'messages':
      return curl(`${base}/messages`, { model, messages, max_tokens: tokens }, 'x-api-key:', 'anthropic-version: 2023-06-01');
    case 'responses':
      return curl(`${base}/responses`, { model, input: 'Hello', max_output_tokens: tokens });
    case 'images':
      return curl(`${base}/images/generations`, { model, prompt: 'A quiet lake at sunrise', n: 1 });
    case 'embeddings':
      return curl(`${base}/embeddings`, { model, input: 'Hello' });
    case 'chat':
      return curl(`${base}/chat/completions`, { model, messages, max_tokens: tokens });
  }
}

const jsKey = [
  'const apiKey = process.env.NIU_API_KEY;',
  "if (!apiKey) throw new Error('Set NIU_API_KEY');",
];

export function buildVideoQuickStartSnippets(base: string, model: string) {
  const endpoint = `${base}/video/jobs`;
  const payload = { model, content: [{ type: 'text', text: 'A calm mountain lake at sunrise' }] };
  return {
    curl: curl(endpoint, payload),
    js: [
      ...jsKey,
      `const response = await fetch(${JSON.stringify(endpoint)}, {`,
      "  method: 'POST',",
      "  headers: { Authorization: 'Bearer ' + apiKey, 'Content-Type': 'application/json' },",
      `  body: JSON.stringify(${JSON.stringify(payload)}),`,
      '});',
      'console.log(await response.json());',
    ].join('\n'),
    python: [
      'import os',
      'import requests',
      '',
      'response = requests.post(',
      `    ${JSON.stringify(endpoint)},`,
      '    headers={"Authorization": "Bearer " + os.environ["NIU_API_KEY"]},',
      `    json=${JSON.stringify(payload)},`,
      '    timeout=120,',
      ')',
      'response.raise_for_status()',
      'print(response.json())',
    ].join('\n'),
  };
}

export function buildQuickStartSnippets(base: string, model: string, protocol: Protocol, outputLimit?: number): Record<Target, string> {
  const origin = base.replace(/\/v1(?:beta)?$/, '');
  const id = JSON.stringify(model);
  const endpoint = JSON.stringify(base);
  const tokens = Math.min(outputLimit ?? 64, 64);
  const claudeTokens = Math.min(outputLimit ?? 1024, 4096);
  return {
    curl: curlExample(base, model, protocol, tokens),
    images: curlExample(base, model, 'images'),
    openai: [
      "import OpenAI from 'openai';",
      '',
      ...jsKey,
      `const client = new OpenAI({ baseURL: ${endpoint}, apiKey });`,
      'const completion = await client.chat.completions.create({',
      `  model: ${id},`,
      "  messages: [{ role: 'user', content: 'Hello from Niu' }],",
      `  max_tokens: ${tokens},`,
      '});',
      'console.log(completion.choices[0].message.content);',
    ].join('\n'),
    'openai-python': [
      'import os',
      'from openai import OpenAI',
      '',
      'client = OpenAI(',
      `    base_url=${endpoint},`,
      '    api_key=os.environ["NIU_API_KEY"],',
      ')',
      'completion = client.chat.completions.create(',
      `    model=${id},`,
      '    messages=[{"role": "user", "content": "Hello from Niu"}],',
      `    max_tokens=${tokens},`,
      ')',
      'print(completion.choices[0].message.content)',
    ].join('\n'),
    anthropic: [
      "import Anthropic from '@anthropic-ai/sdk';",
      '',
      ...jsKey,
      `const client = new Anthropic({ baseURL: ${JSON.stringify(origin)}, apiKey });`,
      'const message = await client.messages.create({',
      `  model: ${id},`,
      `  max_tokens: ${tokens},`,
      "  messages: [{ role: 'user', content: 'Hello from Niu' }],",
      '});',
      'console.log(message.content);',
    ].join('\n'),
    gemini: [
      "import { GoogleGenAI } from '@google/genai';",
      '',
      ...jsKey,
      `const ai = new GoogleGenAI({ apiKey, httpOptions: { apiVersion: 'v1beta', baseUrl: ${JSON.stringify(origin)} } });`,
      'const response = await ai.models.generateContent({',
      `  model: ${id},`,
      "  contents: 'Hello from Niu',",
      `  config: { maxOutputTokens: ${tokens} },`,
      '});',
      'console.log(response.text);',
    ].join('\n'),
    claude: [
      `CLAUDE_CODE_MAX_OUTPUT_TOKENS=${claudeTokens} \\`,
      `ANTHROPIC_BASE_URL=${quote(origin)} \\`,
      `ANTHROPIC_API_KEY="\${NIU_API_KEY:?Set NIU_API_KEY}" \\`,
      `claude --model ${quote(model)}`,
    ].join('\n'),
    codex: [
      `codex --model ${quote(model)}`,
      `  -c ${quote('model_provider="niu"')}`,
      `  -c ${quote('web_search="disabled"')}`,
      `  -c ${quote(`model_providers.niu={name="Niu",base_url=${endpoint},env_key="NIU_API_KEY",wire_api="responses"}`)}`,
    ].join(' \\\n'),
    cursor: JSON.stringify({ mcpServers: { niu: { command: 'niu-mcp', env: { NIU_BASE_URL: base } } } }, null, 2),
  };
}
