import type { VideoSchema } from './video-schema';
import type { CatalogMetadata } from '@/shell/dashboard-context';
export type ProviderIntegrationType = 'openrouter' | 'newapi' | 'litellm' | 'custom' | 'fastrouter' | 'babelark' | 'qiniu' | 'deepseek' | 'google' | 'typesafe' | 'openai' | 'anthropic' | 'qwen' | 'qwen-intl' | 'glm' | 'volcengine' | 'minimax' | 'minimax-cn';
export type ProviderIntegration = {
  integration_type: ProviderIntegrationType | null;
  effective_type: ProviderIntegrationType;
  source: 'connection' | 'provider' | 'unspecified';
  revision: number;
};
export const integrationLabels: Record<ProviderIntegrationType, string> = {
  openrouter: 'OpenRouter', newapi: 'New API', litellm: 'LiteLLM', custom: 'Custom', fastrouter: 'FastRouter', babelark: 'BabelArk', qiniu: 'Qiniu', deepseek: 'DeepSeek', google: 'Google AI Studio', typesafe: 'TypeSafe', openai: 'OpenAI', anthropic: 'Anthropic', qwen: 'Qwen (Qianwen AI)', 'qwen-intl': 'Qwen (QwenCloud)', glm: 'GLM', volcengine: 'Volcengine Ark', minimax: 'MiniMax (minimax.io)', 'minimax-cn': 'MiniMax (minimax.cn)',
};
export const builtinBrandIntegrations = ['openrouter', 'qiniu', 'deepseek', 'google', 'typesafe', 'openai', 'anthropic', 'qwen', 'qwen-intl', 'glm', 'volcengine', 'minimax', 'minimax-cn', 'babelark', 'fastrouter'] as const;
export type BuiltinBrandIntegrationType = (typeof builtinBrandIntegrations)[number];
const builtinBrandSlugAliases: Record<string, BuiltinBrandIntegrationType> = {
  'google-ai-studio': 'google',
  'google-gemini': 'google',
  'typesafe-ai': 'typesafe',
  'typesafeai': 'typesafe',
  'qwen-qianwen-ai': 'qwen',
  'qwen-qwencloud': 'qwen-intl',
  'qwen-alibaba-cloud-model-studio': 'qwen',
  'glm-zhipu-ai': 'glm',
  'volcengine-ark': 'volcengine',
  'minimax-minimax-io': 'minimax',
  'minimax-minimax-cn': 'minimax-cn',
};
export const gatewayIntegrationTypes: ProviderIntegrationType[] = ['custom', 'newapi', 'litellm'];
export function resolveBuiltinBrandSlug(value: string | null | undefined): BuiltinBrandIntegrationType | null {
  const normalized = value?.trim().toLowerCase();
  if (!normalized) return null;
  if ((builtinBrandIntegrations as readonly string[]).includes(normalized)) {
    return normalized as BuiltinBrandIntegrationType;
  }
  return builtinBrandSlugAliases[normalized] ?? null;
}
export function isBuiltinBrandIntegration(value: string | null | undefined): value is BuiltinBrandIntegrationType {
  return Boolean(value && (builtinBrandIntegrations as readonly string[]).includes(value));
}
export type ProviderAdapter = 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark';
export type VendorAdapter = ProviderAdapter;

export const providerAdapterLabels: Record<ProviderAdapter, string> = {
  openrouter: 'OpenRouter', openai: 'OpenAI', anthropic: 'Anthropic',
  gemini: 'Google Gemini', ark: 'Volcengine Ark',
};
export const vendorAdapterLabels = providerAdapterLabels;

export const providerAdapterApiLabels: Record<ProviderAdapter, string> = {
  openrouter: 'OpenRouter API', openai: 'OpenAI-compatible API',
  anthropic: 'Anthropic Messages API', gemini: 'Google Gemini API', ark: 'Ark-compatible API',
};
export const vendorAdapterApiLabels = providerAdapterApiLabels;

import type {
  OnboardProviderCredentialResult,
  PlatformProbeExpenseRecord,
  ProviderCredentialOnboardingState,
  ProviderCredentialPauseImpact,
  VendorCredentialIdentity,
  VendorModelReadinessRecord,
  VendorOnboardingJob,
} from '@niu-io/sdk/admin';

export type {
  OnboardProviderCredentialResult,
  PlatformProbeExpenseRecord,
  ProviderCredentialOnboardingState,
  ProviderCredentialPauseImpact,
  VendorCredentialIdentity,
  VendorModelReadinessRecord,
  VendorOnboardingJob,
};

export type ProviderConnection = {
  id: string;
  name: string;
  adapter: ProviderAdapter;
  api_base: string;
  enabled: boolean;
  revision: number;
  has_credential: boolean;
  rotation_pending?: boolean;
  cooling_down?: boolean;
  cooldown_awaiting_verification?: boolean;
  cooldown_until?: string | null;
  unhealthy_model_count?: number;
  served_models_count?: number;
  healthy_served_models_count?: number;
  owner_funded?: boolean;
  access_scope?: 'commercial' | 'personal' | 'internal';
  provider?: { id: string; name: string } | null;
  supplier?: { id: string; name: string } | null;
  identity?: VendorCredentialIdentity | null;
};
export type Vendor = ProviderConnection;

/** Format stable human-readable credential identity without ever exposing UUIDs. */
export function formatCredentialBadge(identity?: VendorCredentialIdentity | null): {
  shortLabel: string | null;
  maskedLast4: string | null;
  disambiguator: string | null;
} {
  if (!identity) return { shortLabel: null, maskedLast4: null, disambiguator: null };
  return {
    shortLabel: identity.short_label || null,
    maskedLast4: identity.key_last4 ? `••••${identity.key_last4}` : null,
    disambiguator: identity.same_last4_disambiguator > 1 ? `#${identity.same_last4_disambiguator}` : null,
  };
}

export type ModelCapabilities = {
  catalog?: CatalogMetadata;
  video_schema?: VideoSchema;
  supports_tool_calls: boolean;
  supports_streaming_tool_calls: boolean;
  supports_structured_output: boolean;
  supports_embeddings: boolean;
  supports_embedding_dimensions: boolean;
  supports_embedding_base64: boolean;
  supports_responses: boolean;
  supports_messages: boolean;
  supports_messages_streaming: boolean;
  supports_messages_tools: boolean;
  supports_messages_streaming_tools: boolean;
  supports_generate_content: boolean;
  supports_generate_content_streaming: boolean;
};

export type ProviderModel = {
  public_model_id?: string | null;
  alias: string;
  vendor_id: string;
  upstream_model: string;
  public_catalog: boolean;
  enabled: boolean;
  capabilities: ModelCapabilities;
  available?: boolean;
  configured_enabled?: boolean;
  upstream_isolated?: boolean;
  health_issue?: string | null;
  has_text_offer?: boolean;
  owner_funded?: boolean;
  pricing: Record<string, unknown> | null;
  revision: number;
};
export type VendorModel = ProviderModel;

export type ProviderCatalogModel = {
  openrouter_text_price?: import('@niu-io/sdk/admin').ProviderCatalogModel['openrouter_text_price'];
  public_text_price?: import('@niu-io/sdk/admin').ProviderCatalogModel['public_text_price'];
  catalog?: CatalogMetadata;
  id: string;
  name: string;
  context_length: number | null;
};

export type ProviderDiscoveryEvidence = {
  integration: ProviderIntegration;
  inventory_scope: 'credential_filtered' | 'instance_reported';
  credential_access: 'catalog_read_succeeded';
  inference_verified: false;
  management_access: 'not_checked';
  prices: 'advertised_only';
};

export type ProviderModelCheck = {
  status:
    | 'connected'
    | 'credentials_rejected'
    | 'account_chat_banned'
    | 'endpoint_unavailable'
    | 'private_endpoint_blocked'
    | 'invalid_endpoint'
    | 'redirect_blocked'
    | 'provider_rate_limited'
    | 'provider_error'
    | 'model_catalog_unavailable'
    | 'model_catalog_too_large'
    | 'invalid_model_catalog';
  model: 'listed' | 'not_listed' | 'unknown';
  http_status: number | null;
  duration_ms: number;
  checked_at_ms: number;
};

export type ProviderConnectionWrite = {
  name: string;
  api_base: string;
  enabled: boolean;
  api_key?: string;
  expected_revision: number;
};
export type VendorWrite = ProviderConnectionWrite;

export type ModelWrite = Omit<ProviderModel, 'public_model_id' | 'vendor_id' | 'revision' | 'pricing' | 'available' | 'owner_funded'> & {
  pricing?: Record<string, unknown> | null;
  expected_revision: number | null;
};

import { ApiRequestError as ProviderRequestError, cachedGet, markCachedStale, peekCachedGet, prefetchGet, request } from '@/lib/api-client';
export { cachedGet, markCachedStale, peekCachedGet, prefetchGet, ProviderRequestError, ProviderRequestError as VendorRequestError, request };

// A timeout, transport failure or server error cannot establish that a write
// was rejected before commit. Explicit client rejections retain correction flow.
export function writeMayHaveCommitted(reason: unknown): boolean {
  return !(reason instanceof ProviderRequestError && reason.status >= 400 && reason.status < 500 && reason.status !== 408);
}

export function defaultApiBase(adapter: ProviderAdapter) {
  const defaults: Record<ProviderAdapter, string> = {
    openrouter: 'https://openrouter.ai/api/v1', openai: 'https://api.openai.com/v1',
    anthropic: 'https://api.anthropic.com/v1', gemini: 'https://generativelanguage.googleapis.com/v1beta',
    // Ark-compatible services need their own explicit configured endpoint.
    ark: '',
  };
  return defaults[adapter];
}

export function emptyCapabilities(): ModelCapabilities {
  return {
    supports_tool_calls: false,
    supports_streaming_tool_calls: false,
    supports_structured_output: false,
    supports_embeddings: false,
    supports_embedding_dimensions: false,
    supports_embedding_base64: false,
    supports_responses: false,
    supports_messages: false,
    supports_messages_streaming: false,
    supports_messages_tools: false,
    supports_messages_streaming_tools: false,
    supports_generate_content: false,
    supports_generate_content_streaming: false,
  };
}

const NON_CHAT_MODALITY_TOKENS = new Set([
  'video', 'seedance', 'wan2', 'kling', 'veo', 'sora', 'vidu', 'hailuo', 'luma',
  'runway', 'seedream', 'flux', 'imagen', 'kolors', 'embedding', 'embeddings',
  'embed', 'rerank', 'reranker', 'whisper', 'tts', 'asr', 'moderation',
]);

function hasNonChatModalityToken(identifier?: string): boolean {
  if (!identifier) return false;
  return identifier
    .split(/[^A-Za-z0-9]+/)
    .some(token => token.length > 0 && NON_CHAT_MODALITY_TOKENS.has(token.toLowerCase()));
}

/** Default capabilities for a newly created model route: standard OpenAI-compatible
 *  Chat models default-allow tools & structured output unless upstream catalog
 *  parameters explicitly omit them or the model is a non-chat modality. */
export function defaultCapabilitiesForAdapter(
  adapter?: ProviderAdapter,
  upstreamModel?: string,
  catalog?: ProviderCatalogModel['catalog'],
): ModelCapabilities {
  const base = emptyCapabilities();
  if (adapter !== 'openai' && adapter !== 'openrouter') return base;
  const outputs = catalog?.output_modalities;
  const nonTextOutput = Array.isArray(outputs) && outputs.length > 0 && !outputs.includes('text');
  if (nonTextOutput || hasNonChatModalityToken(upstreamModel)) return base;
  const params = catalog?.supported_parameters;
  if (Array.isArray(params) && params.length > 0) {
    const lower = new Set(params.map(p => p.toLowerCase()));
    const tools = lower.has('tools');
    return {
      ...base,
      supports_tool_calls: tools,
      supports_streaming_tool_calls: tools,
      supports_structured_output: lower.has('structured_outputs') || lower.has('response_format'),
      supports_responses: lower.has('responses'),
    };
  }
  return {
    ...base,
    supports_tool_calls: true,
    supports_streaming_tool_calls: true,
    supports_structured_output: true,
  };
}
