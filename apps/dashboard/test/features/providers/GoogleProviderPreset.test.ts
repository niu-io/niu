import { expect, it } from 'vitest';
import { builtinBrandIntegrations, isBuiltinBrandIntegration, resolveBuiltinBrandSlug } from '../../../app/features/providers/api';
import {
  isQwenTokenPlanKeyMismatch,
  providerPreset,
  qwenTokenPlanEndpointFor,
} from '../../../app/features/providers/provider-presets';

const official = [
  ['google', 'Google AI Studio', 'gemini', 'https://generativelanguage.googleapis.com/v1beta'],
  ['typesafe', 'TypeSafe', 'openai', 'https://api.typesafe.ai/v1'],
  ['openai', 'OpenAI', 'openai', 'https://api.openai.com/v1'],
  ['anthropic', 'Anthropic', 'anthropic', 'https://api.anthropic.com/v1'],
  ['qwen', 'Qwen (Qianwen AI)', 'openai', 'https://maas.qianwenaiapi.com/compatible-mode/v1'],
  ['qwen-intl', 'Qwen (QwenCloud)', 'openai', 'https://maas.qwencloudapi.com/compatible-mode/v1'],
  ['glm', 'GLM (Zhipu AI)', 'openai', 'https://open.bigmodel.cn/api/paas/v4'],
  ['volcengine', 'Volcengine Ark', 'ark', 'https://ark.cn-beijing.volces.com/api/v3'],
  ['minimax', 'MiniMax (minimax.io)', 'openai', 'https://api.minimax.io/v1'],
  ['minimax-cn', 'MiniMax (minimax.cn)', 'openai', 'https://api.minimax.cn/v1'],
] as const;

it.each(official)('maps the official %s descriptor to its protocol, brand mark and built-in identity', (id, name, protocol, apiBase) => {
  const preset = providerPreset({
    id, name, protocol, api_base: apiBase, website: 'https://example.invalid',
    price_support: 'official_catalog_unqualified', price_source: 'https://example.invalid/pricing',
    adapter_version: '1', capabilities: ['official_endpoint'], price_currency: null,
  });
  expect(preset.adapter).toBe(protocol);
  expect(preset.integration).toBe(id);
  expect(preset.apiBase).toBe(apiBase);
  expect(preset.logo).toBeTruthy();
  expect(isBuiltinBrandIntegration(id)).toBe(true);
  expect(resolveBuiltinBrandSlug(id)).toBe(id);
  expect(builtinBrandIntegrations).toContain(id);
});

it('normalizes auto-generated official Provider slugs to canonical built-in brand IDs', () => {
  expect(resolveBuiltinBrandSlug('google-ai-studio')).toBe('google');
  expect(resolveBuiltinBrandSlug('Google-AI-Studio')).toBe('google');
  expect(resolveBuiltinBrandSlug('typesafe')).toBe('typesafe');
  expect(resolveBuiltinBrandSlug('typesafe-ai')).toBe('typesafe');
  expect(resolveBuiltinBrandSlug('TypeSafeAI')).toBe('typesafe');
  expect(resolveBuiltinBrandSlug('qwen-qianwen-ai')).toBe('qwen');
  expect(resolveBuiltinBrandSlug('qwen-qwencloud')).toBe('qwen-intl');
  expect(resolveBuiltinBrandSlug('qwen-alibaba-cloud-model-studio')).toBe('qwen');
  expect(resolveBuiltinBrandSlug('glm-zhipu-ai')).toBe('glm');
  expect(resolveBuiltinBrandSlug('volcengine-ark')).toBe('volcengine');
  expect(resolveBuiltinBrandSlug('minimax-minimax-io')).toBe('minimax');
  expect(resolveBuiltinBrandSlug('minimax-minimax-cn')).toBe('minimax-cn');
  expect(resolveBuiltinBrandSlug('custom-gateway')).toBeNull();
  expect(resolveBuiltinBrandSlug('openrouter-byok')).toBeNull();
  expect(resolveBuiltinBrandSlug('')).toBeNull();
  expect(resolveBuiltinBrandSlug(null)).toBeNull();
});

it('recognizes every official endpoint host with its brand mark', async () => {
  const { connectionIdentity, identifyProvider, modelIdentity } = await import('../../../app/lib/providers');
  const hosts: Array<[string, string]> = [
    ['https://generativelanguage.googleapis.com/v1beta', 'google'],
    ['https://api.typesafe.ai/v1', 'typesafe'],
    ['https://api.openai.com/v1', 'openai'],
    ['https://api.anthropic.com/v1', 'anthropic'],
    ['https://maas.qianwenaiapi.com/compatible-mode/v1', 'qwen'],
    ['https://cn-beijing.maas.qianwenaiapi.com/compatible-mode/v1', 'qwen'],
    ['https://maas.qwencloudapi.com/compatible-mode/v1', 'qwen'],
    ['https://dashscope.aliyuncs.com/compatible-mode/v1', 'qwen'],
    ['https://ws-123.cn-beijing.maas.aliyuncs.com/compatible-mode/v1', 'qwen'],
    ['https://open.bigmodel.cn/api/paas/v4', 'zai'], ['https://ark.cn-beijing.volces.com/api/v3', 'volcengine'],
    ['https://api.minimax.io/v1', 'minimax'], ['https://api.minimax.cn/v1', 'minimax'],
  ];
  for (const [api_base, id] of hosts) {
    const identity = connectionIdentity({ name: 'x', api_base, adapter: 'openai' });
    expect(identity.id).toBe(id);
    expect(identity.logo).toBeTruthy();
  }
  expect(identifyProvider('TypeSafe')?.logo).toBeTruthy();
  expect(identifyProvider('TypeSafeAI')?.id).toBe('typesafe');
  const jev = modelIdentity({ id: 'typesafe/jev-1.14' });
  expect(jev.id).toBe('typesafe');
  expect(jev.logo).toBeTruthy();
});

it('flags sk-sp- Qwen Token Plan keys pasted against pay-as-you-go Qwen endpoints', () => {
  expect(isQwenTokenPlanKeyMismatch('sk-sp-123456', 'https://maas.qianwenaiapi.com/compatible-mode/v1', 'qwen')).toBe(true);
  expect(isQwenTokenPlanKeyMismatch('sk-sp-123456', 'https://maas.qwencloudapi.com/compatible-mode/v1', 'qwen-intl')).toBe(true);
  expect(isQwenTokenPlanKeyMismatch('sk-sp-123456', 'https://dashscope.aliyuncs.com/compatible-mode/v1')).toBe(true);
  expect(isQwenTokenPlanKeyMismatch('sk-sp-123456', 'https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1', 'qwen')).toBe(false);
  expect(isQwenTokenPlanKeyMismatch('sk-ws-123456', 'https://maas.qianwenaiapi.com/compatible-mode/v1', 'qwen')).toBe(false);
  expect(isQwenTokenPlanKeyMismatch('sk-sp-123456', 'https://api.openai.com/v1', 'openai')).toBe(false);
  expect(qwenTokenPlanEndpointFor('https://maas.qianwenaiapi.com/compatible-mode/v1', 'qwen'))
    .toBe('https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1');
  expect(qwenTokenPlanEndpointFor('https://maas.qwencloudapi.com/compatible-mode/v1', 'qwen-intl'))
    .toBe('https://token-plan.maas.qwencloudapi.com/compatible-mode/v1');
});

it('bundles a dedicated brand mark for every built-in Provider preset', () => {
  for (const id of builtinBrandIntegrations) {
    const preset = providerPreset({
      id,
      name: id,
      protocol: 'openai',
      api_base: 'https://example.invalid/v1',
      website: 'https://example.invalid',
      price_support: 'official_catalog_unqualified',
      price_source: 'https://example.invalid/pricing',
      adapter_version: '1',
      capabilities: [],
      price_currency: null,
    });
    expect(preset.logo, `missing bundled logo for built-in preset ${id}`).toBeTruthy();
  }
});
