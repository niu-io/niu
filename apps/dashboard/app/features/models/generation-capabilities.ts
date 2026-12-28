import type { Model } from '@/shell/dashboard-context';

// The gateway exposes the effective route limit at the top level. Some
// workspace listings carry only the provider's catalog metadata.
export function modelOutputLimit(model: Model): number | undefined {
  const value = model.max_output_tokens ?? model.catalog?.max_completion_tokens;
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0 ? value : undefined;
}

export type ModelProtocolSupport = {
  chat: boolean;
  responses: boolean;
  messages: boolean;
  generateContent: boolean;
  images: boolean;
  embeddings: boolean;
  video: boolean;
  explicit: boolean;
};

function hasExplicitProtocolCapabilities(model: Model): boolean {
  const caps = model.capabilities;
  if (!caps) return false;
  return (
    typeof caps.chat_completions === 'boolean' ||
    typeof caps.image_generation === 'boolean' ||
    typeof caps.embeddings === 'boolean' ||
    typeof caps.supports_embeddings === 'boolean' ||
    typeof caps.responses === 'boolean' ||
    typeof caps.supports_responses === 'boolean' ||
    typeof caps.messages === 'boolean' ||
    typeof caps.supports_messages === 'boolean' ||
    typeof caps.generate_content === 'boolean' ||
    typeof caps.supports_generate_content === 'boolean' ||
    typeof caps.video === 'boolean'
  );
}

// Text output is shared by Chat, Responses, Messages and Gemini. A modality
// or an ID alone cannot establish support for a particular wire protocol.
export function generationCapability(model: Model, kind: 'chat' | 'video'): boolean | null {
  const current = kind === 'chat' ? model.capabilities?.chat_completions : model.capabilities?.video;
  if (typeof current === 'boolean') return current;
  const declared = model.generation_capabilities?.[kind];
  if (typeof declared === 'boolean') return declared;
  return hasExplicitProtocolCapabilities(model) ? false : null;
}

export function modelProtocolSupport(model: Model): ModelProtocolSupport {
  const explicit = hasExplicitProtocolCapabilities(model);
  const caps = model.capabilities;
  return {
    chat: generationCapability(model, 'chat') === true,
    responses: (caps?.responses ?? caps?.supports_responses) === true,
    messages: (caps?.messages ?? caps?.supports_messages) === true,
    generateContent: (caps?.generate_content ?? caps?.supports_generate_content) === true,
    images: (caps?.image_generation ?? model.generation_capabilities?.image) === true,
    embeddings: (caps?.embeddings ?? caps?.supports_embeddings) === true,
    video: generationCapability(model, 'video') === true,
    explicit,
  };
}
