import openrouter from '@/assets/providers/openrouter.svg';
import fastrouter from '@/assets/providers/fastrouter.png';
import babelark from '@/assets/providers/babelark.png';
import qiniu from '@/assets/providers/qiniu-color.svg';
import deepseek from '@/assets/providers/deepseek-color.svg';
import gemini from '@/assets/providers/gemini-color.svg';
import openai from '@/assets/providers/openai.svg';
import anthropic from '@/assets/providers/anthropic.svg';
import qwen from '@/assets/providers/qwen-color.svg';
import zai from '@/assets/providers/zai.svg';
import volcengine from '@/assets/providers/volcengine-color.svg';
import typesafe from '@/assets/providers/typesafe.png';
import minimax from '@/assets/providers/minimax-color.svg';
import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import { catalogTitle, modelDeveloper } from '@/lib/providers';
import type { ProviderAdapter, ProviderIntegrationType } from './api';

/** Only brand presentation is bundled; connection instructions come from the backend registry. */
const brands: Record<string, { logo: string; monochrome?: boolean }> = {
  openrouter: { logo: openrouter, monochrome: true },
  fastrouter: { logo: fastrouter },
  babelark: { logo: babelark },
  qiniu: { logo: qiniu },
  deepseek: { logo: deepseek },
  google: { logo: gemini },
  openai: { logo: openai, monochrome: true },
  anthropic: { logo: anthropic, monochrome: true },
  qwen: { logo: qwen },
  glm: { logo: zai, monochrome: true },
  volcengine: { logo: volcengine },
  typesafe: { logo: typesafe },
  minimax: { logo: minimax },
  'minimax-cn': { logo: minimax },
};

export type ApiKeyUrlKind = 'direct' | 'guide';

export type ProviderPreset = {
  id: string;
  name: string;
  adapter: ProviderAdapter;
  apiBase: string;
  website: string;
  apiKeyUrl?: string;
  apiKeyUrlKind?: ApiKeyUrlKind;
  modelFamilies: string[];
  knownModelNames: string[];
  logo?: string;
  monochrome?: boolean;
  integration: ProviderIntegrationType;
  familyHint?: string;
};

const familyHints: Record<string, string> = {
  google: 'Gemini',
  anthropic: 'Claude',
  deepseek: 'DeepSeek',
  openai: 'GPT',
  typesafe: 'Jev',
  qwen: 'Qwen',
  glm: 'GLM',
  volcengine: 'Doubao',
  minimax: 'MiniMax',
  'minimax-cn': 'MiniMax',
  openrouter: 'OpenRouter',
  qiniu: 'Qiniu',
  babelark: 'BabelArk',
  fastrouter: 'FastRouter',
};

const defaultModelFamilies: Record<string, readonly string[]> = {
  google: ['google', 'gemini', 'gemma', 'imagen', 'veo'],
  anthropic: ['anthropic', 'claude'],
  deepseek: ['deepseek'],
  openai: ['openai', 'gpt', 'chatgpt', 'o1', 'o3', 'o4', 'sora', 'dall-e', 'whisper'],
  typesafe: ['typesafe', 'jev', 'systemone', 'system one'],
  qwen: ['qwen', 'qwq', 'qvq', 'wan', 'wanx', 'dashscope', 'alibaba'],
  glm: ['glm', 'chatglm', 'zhipu', 'zai', 'z-ai', 'cogview', 'cogvideo'],
  volcengine: ['volcengine', 'doubao', 'seedance', 'seedream', 'ark', 'bytedance'],
  minimax: ['minimax', 'abab', 'hailuo'],
  'minimax-cn': ['minimax', 'abab', 'hailuo'],
  openrouter: ['openrouter'],
  qiniu: ['qiniu', 'conatus'],
  babelark: ['babelark'],
  fastrouter: ['fastrouter'],
};

/** Map `modelDeveloper()` developer IDs to their official built-in preset IDs. */
const developerToPresetIds: Record<string, readonly string[]> = {
  google: ['google'],
  anthropic: ['anthropic'],
  openai: ['openai'],
  deepseek: ['deepseek'],
  qwen: ['qwen'],
  zai: ['glm'],
  bytedance: ['volcengine'],
  volcengine: ['volcengine'],
  minimax: ['minimax', 'minimax-cn'],
  qiniu: ['qiniu'],
  typesafe: ['typesafe'],
};

const distributorNamespaces = new Set(['openrouter', 'qiniu', 'fastrouter', 'babelark']);

export function presetFamilyHint(presetId: string | undefined): string {
  return presetId ? familyHints[presetId] ?? '' : '';
}

export function normalizeSearchText(value: string): string {
  return value
    .trim()
    .toLowerCase()
    .replace(/^models\//, '')
    .replace(/[-_/:.\s]+/g, ' ')
    .trim();
}

export function compactSearchText(value: string): string {
  return normalizeSearchText(value).replace(/\s+/g, '');
}

function tokenMatchesFamily(token: string, family: string): boolean {
  if (token === family) return true;
  if (!token.startsWith(family)) return false;
  const next = token[family.length];
  if (!next) return true;
  if (next === '/' || next === '-' || next === '_' || next === '.' || next === ':' || next === ' ') {
    return true;
  }
  return family.length >= 3 && next >= '0' && next <= '9';
}

function queryReferencesFamily(rawQuery: string, families: ReadonlySet<string>): boolean {
  const lowered = rawQuery.trim().toLowerCase().replace(/^models\//, '');
  if (!lowered || families.size === 0) return false;

  const segments = lowered.split('/').map(s => s.trim()).filter(Boolean);
  for (const segment of segments) {
    for (const family of families) {
      if (tokenMatchesFamily(segment, family)) return true;
    }
    const tokens = segment.split(/[-_.: ]+/).filter(Boolean);
    const first = tokens[0];
    if (first) {
      for (const family of families) {
        if (tokenMatchesFamily(first, family)) return true;
      }
    }
  }
  return false;
}

export type ProviderSearchCandidate = {
  id?: string;
  name: string;
  slug?: string;
  integrationType?: string;
  preset?: ProviderPreset | null;
  knownModelNames?: ReadonlyArray<string>;
  keyHints?: ReadonlyArray<string>;
};

/**
 * Unified, version-agnostic search across providers, presets, known catalog
 * models, aliases, display titles, and model families (niu-b5il.43).
 *
 * Matches e.g. `Gemini`, `gemini-3.8-flash`, `Gemini 3.8 Flash`, and full
 * catalog IDs like `google/gemini-3.8-flash` both before and after setup.
 */
export function matchesProviderOrModelQuery(
  rawQuery: string,
  candidate: ProviderSearchCandidate,
): boolean {
  const trimmed = rawQuery.trim();
  if (!trimmed) return true;
  const lowered = trimmed.toLowerCase();
  const normalizedQuery = normalizeSearchText(trimmed);
  const compactQuery = compactSearchText(trimmed);

  const presetId = candidate.preset?.id ?? candidate.integrationType ?? candidate.slug;
  const familyHint = presetFamilyHint(presetId);

  const rawValues: string[] = [
    candidate.name,
    candidate.id ?? '',
    candidate.slug ?? '',
    candidate.integrationType ?? '',
    candidate.preset?.id ?? '',
    candidate.preset?.name ?? '',
    familyHint,
    ...(candidate.keyHints ?? []),
  ];

  const allKnownModels = new Set<string>([
    ...(candidate.knownModelNames ?? []),
    ...(candidate.preset?.knownModelNames ?? []),
  ]);
  for (const modelName of allKnownModels) {
    rawValues.push(modelName);
    const title = catalogTitle(modelName);
    if (title && title !== modelName) rawValues.push(title);
  }

  for (const field of rawValues) {
    if (!field) continue;
    const fieldLower = field.toLowerCase();
    if (fieldLower.includes(lowered)) return true;
    if (normalizedQuery && normalizeSearchText(field).includes(normalizedQuery)) return true;
    if (compactQuery.length >= 3 && compactSearchText(field).includes(compactQuery)) return true;
  }

  // Version-agnostic family & official-developer matching for full model IDs / names
  // (e.g. `google/gemini-3.8-flash`, `gemini-3.8-flash`, `Gemini 3.8 Flash`, `System One` / `SystemOne`).
  const families = new Set<string>([
    ...(candidate.preset?.modelFamilies ?? []),
    ...(presetId && defaultModelFamilies[presetId] ? defaultModelFamilies[presetId] : []),
  ]);

  if (queryReferencesFamily(trimmed, families)) {
    return true;
  }
  if (compactQuery.length >= 3) {
    for (const family of families) {
      const compactFamily = compactSearchText(family);
      if (compactFamily && (compactFamily === compactQuery || compactFamily.includes(compactQuery) || compactQuery.startsWith(compactFamily))) {
        return true;
      }
    }
  }

  // Also resolve via shared developer identifier (handles e.g. `doubao-seed-2.0` -> `volcengine`,
  // `glm-4.7` -> `glm`, `google/gemini-3.8-flash` -> `google`), while keeping routing namespaces clean.
  const firstSegment = lowered.split('/')[0]?.trim();
  if (firstSegment && distributorNamespaces.has(firstSegment) && presetId === firstSegment) {
    return true;
  }
  const developer = modelDeveloper({ id: trimmed });
  if (developer && presetId) {
    const mappedPresets = developerToPresetIds[developer.id] ?? [developer.id];
    if (mappedPresets.includes(presetId)) return true;
  }

  return false;
}

export function providerPreset(descriptor: ProviderServiceDescriptor): ProviderPreset {
  const rawKeyUrl = typeof descriptor.api_key_url === 'string' ? descriptor.api_key_url.trim() : '';
  const apiKeyUrl = /^https:\/\//i.test(rawKeyUrl) ? rawKeyUrl : undefined;
  const apiKeyUrlKind: ApiKeyUrlKind | undefined =
    apiKeyUrl && (descriptor.api_key_url_kind === 'direct' || descriptor.api_key_url_kind === 'guide')
      ? descriptor.api_key_url_kind
      : undefined;
  const modelFamilies =
    Array.isArray(descriptor.model_families) && descriptor.model_families.length > 0
      ? descriptor.model_families
      : [...(defaultModelFamilies[descriptor.id] ?? [descriptor.id])];
  const knownModelNames = Array.isArray(descriptor.known_model_names)
    ? descriptor.known_model_names.filter((m): m is string => typeof m === 'string' && m.trim().length > 0)
    : [];
  return {
    id: descriptor.id,
    name: descriptor.name,
    adapter: descriptor.protocol,
    apiBase: descriptor.api_base,
    website: descriptor.website,
    apiKeyUrl,
    apiKeyUrlKind,
    modelFamilies,
    knownModelNames,
    integration: descriptor.id,
    familyHint: familyHints[descriptor.id],
    ...brands[descriptor.id],
  };
}
