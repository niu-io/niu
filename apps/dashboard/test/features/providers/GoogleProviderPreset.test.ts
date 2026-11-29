import { expect, it } from 'vitest';
import { builtinBrandIntegrations, isBuiltinBrandIntegration } from '../../../app/features/providers/api';
import { providerPreset } from '../../../app/features/providers/provider-presets';

const official = [
  ['google', 'Google AI Studio', 'gemini', 'https://generativelanguage.googleapis.com/v1beta'],
  ['openai', 'OpenAI', 'openai', 'https://api.openai.com/v1'],
  ['anthropic', 'Anthropic', 'anthropic', 'https://api.anthropic.com/v1'],
  ['qwen', 'Qwen (Alibaba Cloud Model Studio)', 'openai', 'https://dashscope.aliyuncs.com/compatible-mode/v1'],
  ['glm', 'GLM (Zhipu AI)', 'openai', 'https://open.bigmodel.cn/api/paas/v4'],
  ['volcengine', 'Volcengine Ark', 'ark', 'https://ark.cn-beijing.volces.com/api/v3'],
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
  expect(builtinBrandIntegrations).toContain(id);
});
