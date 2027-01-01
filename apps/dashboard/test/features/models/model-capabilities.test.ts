import { describe, expect, it } from 'vitest';
import { emptyCapabilities, matchesCapabilities, modelCapabilityTags } from '@/features/models/model-capabilities';
const model = {id:'example',public_catalog:true,catalog:{input_modalities:['text','image'],output_modalities:['text'],supported_parameters:['tools','reasoning_effort','response_format']}};
describe('catalog capabilities', () => {
  it('uses explicit metadata and does not equate JSON formatting with schema support', () => {
    expect(modelCapabilityTags(model)).toEqual(['Text input','Image input','Text output','Tool calling','Reasoning']);
    expect(modelCapabilityTags({id:'reasoning-vision-tools',public_catalog:true,catalog:{description:'supports everything'}})).toEqual([]);
  });
  it('combines modality groups and requires every selected capability', () => {
    expect(matchesCapabilities(model, {...emptyCapabilities(),input:['image','audio'],output:['text'],features:['tools','reasoning']})).toBe(true);
    expect(matchesCapabilities(model, {...emptyCapabilities(),features:['tools','structured_outputs']})).toBe(false);
    expect(matchesCapabilities(model, {...emptyCapabilities(),output:['video']})).toBe(false);
    expect(matchesCapabilities({id:'unknown',public_catalog:true}, {...emptyCapabilities(),input:['text']})).toBe(false);
  });
  it('falls back from empty catalog modalities to structured capabilities or architecture and surfaces explicit capability booleans', () => {
    const nativeGemini = {
      id: 'google/gemini-4-neon',
      public_catalog: true,
      catalog: { input_modalities: [], output_modalities: [], supported_parameters: [] },
      architecture: { modality: 'text->text', input_modalities: ['text'], output_modalities: ['text'] },
      capabilities: { chat_completions: false, generate_content: true, input_modalities: ['text'], output_modalities: ['text'] },
    };
    expect(modelCapabilityTags(nativeGemini)).toEqual(['Gemini GenerateContent', 'Text input', 'Text output']);
    expect(matchesCapabilities(nativeGemini, { ...emptyCapabilities(), protocol: ['generateContent'] })).toBe(true);
    expect(matchesCapabilities(nativeGemini, { ...emptyCapabilities(), protocol: ['chat'] })).toBe(false);
    expect(matchesCapabilities(nativeGemini, { ...emptyCapabilities(), input: ['text'], output: ['text'] })).toBe(true);

    const structuredChat = {
      id: 'qiniu/deepseek-v4.1-flash',
      public_catalog: true,
      catalog: { input_modalities: ['text', 'image'], output_modalities: ['text'], supported_parameters: ['tools'] },
      capabilities: { chat_completions: true, tool_calls: true, structured_output: true },
    };
    expect(modelCapabilityTags(structuredChat)).toContain('Structured output');
    expect(matchesCapabilities(structuredChat, { ...emptyCapabilities(), features: ['tools', 'structured_outputs'] })).toBe(true);
  });
});
