import { expect, it } from 'vitest';
import { generationCapability, modelProtocolSupport } from '@/features/models/generation-capabilities';
import { capabilityValues } from '@/features/models/model-capabilities';
import type { Model } from '@/shell/dashboard-context';
it.each([
 [{chat:false,video:true},['text'],false,true],
 [{chat:true,video:false},['video'],true,false],
 [{chat:true,video:true},[],true,true],
 [{chat:null,video:false},['text'],null,false],
 [{chat:false,video:false},['text','video'],false,false],
 [null,['text'],null,null],
 [undefined,[],null,null],
])('uses configured generation support before catalog modalities (%j)',(capabilities,outputs,chat,video)=>{
 const model={id:'example',public_catalog:false,catalog:{output_modalities:outputs},generation_capabilities:capabilities} as Model;
 expect(generationCapability(model,'chat')).toBe(chat);expect(generationCapability(model,'video')).toBe(video);
});
it('shows the configured video output instead of stale text metadata for a Video-only route',()=>{
 expect(capabilityValues({id:'video',public_catalog:false,catalog:{output_modalities:['text']},generation_capabilities:{chat:false,video:true}},'output')).toEqual(['video']);
});
it('suppresses OpenAI chat support for native-only routes without chat_completions and reports explicit protocol flags', () => {
  const nativeGemini: Model = {
    id: 'google/gemini-4-neon',
    public_catalog: true,
    catalog: { output_modalities: ['text'] },
    capabilities: { chat_completions: false, responses: false, messages: false, generate_content: true, video: false },
  };
  expect(generationCapability(nativeGemini, 'chat')).toBe(false);
  expect(modelProtocolSupport(nativeGemini)).toEqual({
    chat: false,
    responses: false,
    messages: false,
    generateContent: true,
    video: false,
    explicit: true,
  });

  const nativeMessages: Model = {
    id: 'anthropic/claude-native',
    public_catalog: true,
    catalog: { output_modalities: ['text'] },
    capabilities: { chat_completions: false, messages: true },
  };
  expect(generationCapability(nativeMessages, 'chat')).toBe(false);
  expect(modelProtocolSupport(nativeMessages)).toMatchObject({
    chat: false,
    messages: true,
    generateContent: false,
    explicit: true,
  });
});
