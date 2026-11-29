import { expect, it } from 'vitest';
import { isBuiltinBrandIntegration } from '../../../app/features/providers/api';
import { providerPreset } from '../../../app/features/providers/provider-presets';

it('maps the Google AI Studio descriptor to the native Gemini protocol with its brand mark', () => {
  const preset = providerPreset({
    id: 'google', name: 'Google AI Studio', protocol: 'gemini',
    api_base: 'https://generativelanguage.googleapis.com/v1beta', website: 'https://aistudio.google.com/apikey',
    price_support: 'official_catalog_unqualified', price_source: 'https://ai.google.dev/gemini-api/docs/pricing',
    adapter_version: '1', capabilities: ['native_gemini_protocol'], price_currency: null,
  });
  expect(preset.adapter).toBe('gemini');
  expect(preset.integration).toBe('google');
  expect(preset.logo).toBeTruthy();
  expect(isBuiltinBrandIntegration('google')).toBe(true);
});
