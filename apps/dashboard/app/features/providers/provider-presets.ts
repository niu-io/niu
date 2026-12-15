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

/**
 * Localized common brand aliases (BE1 .140 / 386–387).
 * Allows finding configured and unconfigured providers with everyday Chinese or English names
 * (e.g. `谷歌`, `谷歌 AI`, `深度求索`, `通义千问`, `智谱`, `豆包`, `七牛`) without equating
 * family matches to live model availability.
 */
const localizedBrandAliases: Record<string, readonly string[]> = {
  google: ['google', 'google ai', 'google ai studio', '谷歌', '谷歌 ai', '谷歌ai', '谷歌大模型', '双子座'],
  anthropic: ['anthropic', 'claude', '克劳德'],
  openai: ['openai', 'open ai', 'gpt', 'chatgpt'],
  deepseek: ['deepseek', '深度求索'],
  typesafe: ['typesafe', 'jev', 'systemone', 'system one'],
  qwen: ['qwen', '千问', '通义', '通义千问', '阿里', '阿里云', '百炼'],
  glm: ['glm', '智谱', '智谱清言', 'zhipu'],
  volcengine: ['volcengine', '火山', '火山引擎', '火山方舟', '豆包', '字节', '字节跳动'],
  minimax: ['minimax', '稀宇', '海螺'],
  'minimax-cn': ['minimax', '稀宇', '海螺'],
  qiniu: ['qiniu', '七牛', '七牛云'],
  openrouter: ['openrouter'],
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

/**
 * Detect strings that look like pasted raw API keys/secrets (BE1 .141 / 388–391).
 * A pasted secret must NEVER be echoed, stored, persisted in URLs, copied into
 * custom endpoint dialogs, or used for network requests.
 */
export function looksLikePastedSecret(rawQuery: string): boolean {
  const trimmed = rawQuery.trim();
  if (!trimmed) return false;
  if (/^https?:\/\//i.test(trimmed)) return false;
  if (
    /^(?:sk[-_][A-Za-z0-9_-]{8,}|AIza[A-Za-z0-9_-]{12,}|gsk_[A-Za-z0-9_-]{10,}|xai-[A-Za-z0-9_-]{10,}|anthropic-[A-Za-z0-9_-]{10,}|niu_[A-Za-z0-9_-]{10,}|hf_[A-Za-z0-9]{10,}|bearer\s+\S{12,})$/i.test(
      trimmed,
    )
  ) {
    return true;
  }
  if (
    trimmed.length >= 28 &&
    !/\s/.test(trimmed) &&
    !/\//.test(trimmed) &&
    /[A-Za-z]/.test(trimmed) &&
    /\d/.test(trimmed)
  ) {
    return true;
  }
  return false;
}

/** Extract the clean visible suffix from a masked credential hint (e.g. `•••• 7K2P` -> `7K2P`). */
export function extractKeySuffix(hint: string | null | undefined): string {
  if (!hint) return '';
  const cleaned = hint
    .trim()
    .replace(/^[•·*.…\s-]+/, '')
    .replace(/[•·*.…\s]+$/, '')
    .trim();
  if (!cleaned) return '';
  const parts = cleaned.split(/[•·*.…\s]+/).filter(Boolean);
  return parts[parts.length - 1] ?? cleaned;
}

/** Parse a bilingual visible key ordinal query such as `密钥 2`, `密钥2`, `第2把`, `Key 2`, `#2`. */
export function parseKeyOrdinalQuery(rawQuery: string): { ordinal: number; remainder: string } | null {
  const trimmed = rawQuery.trim();
  if (!trimmed || looksLikePastedSecret(trimmed)) return null;
  const patterns: ReadonlyArray<RegExp> = [
    /(?:密钥|秘钥|钥匙)\s*#?\s*(\d+)/i,
    /第\s*(\d+)\s*(?:把|个)?(?:密钥|秘钥|钥匙)?/i,
    /\bkey\s*#?\s*(\d+)\b/i,
    /^#\s*(\d+)$/,
  ];
  for (const pattern of patterns) {
    const match = pattern.exec(trimmed);
    if (!match) continue;
    const ordinal = Number(match[1]);
    if (!Number.isInteger(ordinal) || ordinal < 1) continue;
    const remainder = trimmed.replace(match[0], ' ').replace(/\s+/g, ' ').trim();
    return { ordinal, remainder };
  }
  return null;
}

export type KeyQuerySearchItem = {
  id: string;
  key_ordinal?: number | null;
  credential_hint?: string | null;
};

/**
 * Exact key-ordinal and masked-suffix lookup for a provider's key list (BE1 .141 / 388–390).
 * Never treats a pasted secret as a match and never falls back to selecting the first key.
 */
export function matchProviderKeyQuery<T extends KeyQuerySearchItem>(
  rawQuery: string,
  keys: ReadonlyArray<T>,
  providerCandidate?: ProviderSearchCandidate,
): { isKeyTargeted: boolean; matchedKeys: T[] } {
  const trimmed = rawQuery.trim();
  if (!trimmed || looksLikePastedSecret(trimmed) || keys.length === 0) {
    return { isKeyTargeted: false, matchedKeys: [] };
  }

  // 1. Explicit ordinal query (`密钥 2`, `Key 2`, `Anthropic 密钥 2`)
  const ordinalParsed = parseKeyOrdinalQuery(trimmed);
  if (ordinalParsed) {
    if (
      ordinalParsed.remainder &&
      providerCandidate &&
      !matchesProviderOrModelQuery(ordinalParsed.remainder, {
        ...providerCandidate,
        keyHints: [],
      })
    ) {
      return { isKeyTargeted: true, matchedKeys: [] };
    }
    const matched = keys.filter((key, idx) => (key.key_ordinal ?? idx + 1) === ordinalParsed.ordinal);
    return { isKeyTargeted: true, matchedKeys: matched };
  }

  // 2. Explicit unknown-legacy-hint query (`suffix unavailable` / `尾号未记录` / `未知尾号`)
  const lowered = trimmed.toLowerCase();
  if (
    lowered.includes('suffix unavailable') ||
    lowered.includes('尾号未记录') ||
    lowered.includes('未知尾号')
  ) {
    const matched = keys.filter(key => !extractKeySuffix(key.credential_hint));
    return { isKeyTargeted: true, matchedKeys: matched };
  }

  // 3. Masked suffix query (`7K2P`, `•••• 7K2P`, `...7k2p`, `Anthropic 7K2P`)
  const hasMaskPrefix = /[•·*…]/.test(trimmed) || trimmed.startsWith('...');
  const rawTokens = trimmed
    .split(/\s+/)
    .map(tok => tok.trim())
    .filter(Boolean);
  const candidateSuffixTokens: Array<{ raw: string; cleaned: string; masked: boolean }> = [];
  if (hasMaskPrefix) {
    const wholeCleaned = extractKeySuffix(trimmed);
    if (wholeCleaned.length >= 2) {
      candidateSuffixTokens.push({ raw: trimmed, cleaned: wholeCleaned, masked: true });
    }
  }
  for (const tok of rawTokens) {
    const tokMasked = /[•·*…]/.test(tok) || tok.startsWith('...');
    const cleaned = extractKeySuffix(tok);
    if (!cleaned) continue;
    if (
      (tokMasked && cleaned.length >= 2 && cleaned.length <= 12) ||
      (!tokMasked && cleaned.length >= 3 && cleaned.length <= 8 && /^[A-Za-z0-9_-]+$/.test(cleaned))
    ) {
      candidateSuffixTokens.push({ raw: tok, cleaned, masked: tokMasked });
    }
  }

  for (const candidateTok of candidateSuffixTokens) {
    const tokenLower = candidateTok.cleaned.toLowerCase();
    // Avoid matching a pure provider/brand/model word unless explicitly masked (e.g. `gpt` or `qwen`)
    if (!candidateTok.masked && providerCandidate) {
      const remainderCheck = rawTokens.length === 1;
      if (
        remainderCheck &&
        matchesProviderOrModelQuery(candidateTok.cleaned, {
          ...providerCandidate,
          keyHints: [],
        })
      ) {
        continue;
      }
    }

    const matched = keys.filter(key => {
      const suffix = extractKeySuffix(key.credential_hint).toLowerCase();
      if (!suffix) return false;
      if (suffix === tokenLower) return true;
      if (tokenLower.length >= 3 && suffix.endsWith(tokenLower)) return true;
      return candidateTok.masked && suffix.includes(tokenLower);
    });

    if (matched.length > 0) {
      // If query also had other tokens (e.g. `Anthropic 7K2P`), require provider match on remainder.
      if (rawTokens.length > 1 && !hasMaskPrefix && providerCandidate) {
        const remainder = rawTokens
          .filter(t => t !== candidateTok.raw)
          .join(' ')
          .trim();
        if (
          remainder &&
          !matchesProviderOrModelQuery(remainder, {
            ...providerCandidate,
            keyHints: [],
          })
        ) {
          continue;
        }
      }
      return { isKeyTargeted: true, matchedKeys: matched };
    }
  }

  return { isKeyTargeted: false, matchedKeys: [] };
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
  if (looksLikePastedSecret(trimmed)) return false;
  const lowered = trimmed.toLowerCase();
  const normalizedQuery = normalizeSearchText(trimmed);
  const compactQuery = compactSearchText(trimmed);

  const presetId = candidate.preset?.id ?? candidate.integrationType ?? candidate.slug;
  const familyHint = presetFamilyHint(presetId);
  const brandAliases = presetId && localizedBrandAliases[presetId] ? localizedBrandAliases[presetId] : [];

  const rawValues: string[] = [
    candidate.name,
    candidate.id ?? '',
    candidate.slug ?? '',
    candidate.integrationType ?? '',
    candidate.preset?.id ?? '',
    candidate.preset?.name ?? '',
    familyHint,
    ...brandAliases,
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
    if (compactQuery.length >= 2 && compactSearchText(field).includes(compactQuery)) return true;
  }

  // Version-agnostic family & official-developer matching for full model IDs / names
  // (e.g. `google/gemini-3.8-flash`, `gemini-3.8-flash`, `Gemini 3.8 Flash`, `System One` / `SystemOne`).
  const families = new Set<string>([
    ...(candidate.preset?.modelFamilies ?? []),
    ...(presetId && defaultModelFamilies[presetId] ? defaultModelFamilies[presetId] : []),
    ...brandAliases,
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

/**
 * BJ1 (416–417): Reject custom provider display nicknames that impersonate
 * a verified built-in official brand while allowing official presets themselves.
 */
export function isReservedBuiltinBrandName(name: string): boolean {
  const normalized = name
    .trim()
    .toLowerCase()
    .replace(/[\s\-_.·/]+/g, '');
  if (!normalized) return false;
  return new Set([
    'openai',
    'anthropic',
    'claude',
    'google',
    'googleaistudio',
    'googleai',
    'googlegemini',
    'gemini',
    'deepseek',
    'openrouter',
    'qwen',
    'alibabacloud',
    'dashscope',
    'glm',
    'zhipu',
    'zhipuai',
    'volcengine',
    'volcengineark',
    'minimax',
    'minimaxio',
    'minimaxcn',
    'qiniu',
    'typesafe',
    'typesafeai',
    'fastrouter',
    'babelark',
    '谷歌',
    '谷歌ai',
    '谷歌aistudio',
    '深度求索',
    '通义千问',
    '智谱',
    '智谱ai',
    '火山引擎',
    '火山方舟',
    '七牛云',
  ]).has(normalized);
}
