import type { Model } from '@/shell/dashboard-context';

export type ModelProtocolSupport = {
  chat: boolean;
  responses: boolean;
  messages: boolean;
  generateContent: boolean;
  video: boolean;
  explicit: boolean;
};

function hasExplicitProtocolCapabilities(model: Model): boolean {
  const caps = model.capabilities;
  if (!caps) return false;
  return (
    typeof caps.chat_completions === 'boolean' ||
    typeof caps.responses === 'boolean' ||
    typeof caps.supports_responses === 'boolean' ||
    typeof caps.messages === 'boolean' ||
    typeof caps.supports_messages === 'boolean' ||
    typeof caps.generate_content === 'boolean' ||
    typeof caps.supports_generate_content === 'boolean' ||
    typeof caps.video === 'boolean'
  );
}

// Current gateway configuration overrides descriptive catalog metadata. Older
// servers can still declare a modality; missing evidence never proves support.
export function generationCapability(model: Model, kind: 'chat' | 'video'): boolean | null {
  if (model.generation_capabilities !== undefined) {
    const value = model.generation_capabilities?.[kind];
    return typeof value === 'boolean' ? value : null;
  }
  if (kind === 'chat' && typeof model.capabilities?.chat_completions === 'boolean') {
    return model.capabilities.chat_completions;
  }
  if (kind === 'video' && typeof model.capabilities?.video === 'boolean') {
    return model.capabilities.video;
  }
  const outputs = model.catalog?.output_modalities;
  return outputs?.length ? outputs.includes(kind === 'chat' ? 'text' : 'video') : null;
}

export function modelProtocolSupport(model: Model): ModelProtocolSupport {
  const explicit = hasExplicitProtocolCapabilities(model);
  const caps = model.capabilities;
  if (explicit && caps) {
    return {
      chat:
        typeof caps.chat_completions === 'boolean'
          ? caps.chat_completions
          : generationCapability(model, 'chat') === true,
      responses: caps.responses === true || caps.supports_responses === true,
      messages: caps.messages === true || caps.supports_messages === true,
      generateContent: caps.generate_content === true || caps.supports_generate_content === true,
      video: caps.video === true || generationCapability(model, 'video') === true,
      explicit: true,
    };
  }
  return {
    chat: generationCapability(model, 'chat') === true,
    responses: false,
    messages: false,
    generateContent: false,
    video: generationCapability(model, 'video') === true,
    explicit: false,
  };
}
