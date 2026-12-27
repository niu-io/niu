const assets = import.meta.glob('../assets/providers/*.{svg,png}', { eager: true, query: '?url', import: 'default' }) as Record<string, string>;
const definitions = [
  ['anthropic', 'Anthropic', 'anthropic', ['anthropic', 'claude']],
  ['openai', 'OpenAI', 'openai', ['openai', 'gpt', 'chatgpt', 'o1', 'o3', 'o4']],
  ['qwen', 'Qwen', 'qwen-color', ['qwen', 'qvq', 'qwq', 'wan', 'wanx', 'alibaba']],
  ['deepseek', 'DeepSeek', 'deepseek-color', ['deepseek', 'deepseek-ai', 'deepseekv', 'deepseekr']],
  ['google', 'Google', 'gemini-color', ['google', 'gemini', 'gemma']],
  ['typesafe', 'TypeSafe', 'typesafe', ['typesafe', 'typesafeai', 'jev']],
  ['meta', 'Meta', 'meta-color', ['meta', 'meta-llama', 'llama']],
  ['mistral', 'Mistral', 'mistral-color', ['mistral', 'mistralai', 'mixtral', 'codestral', 'devstral', 'pixtral']],
  ['moonshot', 'Moonshot AI', 'moonshot', ['moonshot', 'moonshotai', 'kimi']],
  ['zai', 'Z.ai', 'zai', ['z-ai', 'zai', 'z.ai', 'glm', 'chatglm']],
  ['minimax', 'MiniMax', 'minimax-color', ['minimax']],
  ['xai', 'xAI', 'xai', ['x-ai', 'xai', 'grok', 'spacexai', 'spacexsi']],
  ['cohere', 'Cohere', 'cohere-color', ['cohere', 'command']],
  ['nvidia', 'NVIDIA', 'nvidia-color', ['nvidia', 'nemotron']],
  ['bytedance', 'ByteDance', 'bytedance-color', ['bytedance', 'bytedance-seed', 'seed', 'seedance', 'seedream', 'doubao']],
  ['volcengine', 'Volcengine', 'volcengine-color', ['volcengine']],
  ['openrouter', 'OpenRouter', 'openrouter', ['openrouter']],
  ['fastrouter', 'FastRouter', 'fastrouter', ['fastrouter']],
  ['babelark', 'BabelArk', 'babelark', ['babelark']],
  ['qiniu', 'Qiniu', 'qiniu-color', ['qiniu', 'conatus']],
  ['aion-labs', 'Aion Labs', 'aionlabs', ['aion-labs']],
  ['amazon', 'Amazon', 'aws', ['amazon']],
  ['arcee-ai', 'Arcee AI', 'arcee', ['arcee-ai']],
  ['baidu', 'Baidu', 'baidu', ['baidu', 'ernie', 'wenxin']],
  ['fireworks', 'Fireworks', 'fireworks', ['fireworks']],
  ['ibm-granite', 'IBM', 'ibm', ['ibm-granite']],
  ['inception', 'Inception', 'inception', ['inception']],
  ['inclusionai', 'InclusionAI', 'antgroup', ['inclusionai']],
  ['inference-net', 'Inference.net', 'inference', ['inference-net']],
  ['kwaipilot', 'Kwai', 'kwaipilot', ['kwaipilot', 'kling', 'kolors']],
  ['meituan', 'Meituan', 'longcat', ['meituan', 'longcat']],
  ['microsoft', 'Microsoft', 'microsoft', ['microsoft']],
  ['morph', 'Morph', 'morph', ['morph']],
  ['nousresearch', 'Nous Research', 'nousresearch', ['nousresearch']],
  ['perceptron', 'Perceptron', 'perceptron', ['perceptron']],
  ['perplexity', 'Perplexity', 'perplexity', ['perplexity']],
  ['poolside', 'Poolside', 'poolside', ['poolside']],
  ['rekaai', 'Reka', 'reka', ['rekaai']],
  ['relace', 'Relace', 'relace', ['relace']],
  ['sakana', 'Sakana AI', 'sakana', ['sakana']],
  ['stepfun', 'StepFun', 'stepfun', ['stepfun']],
  ['tencent', 'Tencent', 'tencent', ['tencent', 'hunyuan']],
  ['upstage', 'Upstage', 'upstage', ['upstage']],
  ['xiaomi', 'Xiaomi', 'xiaomi', ['xiaomi', 'mimo']],
] as const;
export type ProviderIdentity = { id: string; name: string; logo?: string };
export const providers: ProviderIdentity[] = definitions.map(([id, name, asset]) => ({ id, name, logo: assets[`../assets/providers/${asset}.svg`] ?? assets[`../assets/providers/${asset}.png`] }));
function matchesAliasPrefix(normalized: string, alias: string): boolean {
  if (normalized === alias) return true;
  if (!normalized.startsWith(alias)) return false;
  const next = normalized[alias.length];
  if (next === '/' || next === '-' || next === '_' || next === '.' || next === ':' || next === ' ') return true;
  return alias.length >= 3 && next >= '0' && next <= '9';
}
export function identifyProvider(value?: string): ProviderIdentity | undefined {
  const normalized = value?.trim().toLowerCase();
  if (!normalized) return;
  const index = definitions.findIndex(([, , , aliases]) => aliases.some(alias => matchesAliasPrefix(normalized, alias)));
  return providers[index];
}
export type ModelIdentityInput = {
  id: string;
  upstream_model?: string;
  catalog?: { name?: string | null; name_pinned?: boolean } | null;
};
// These businesses distribute or route model access. Their brand identifies a
// Provider, never the upstream model developer.
const distributorIds = new Set(['fastrouter', 'openrouter', 'babelark', 'qiniu']);
// Route namespaces describe access or transport, not model authorship.
const routingNamespaces = new Set(['byok', ...distributorIds]);
const modelFamilyTokens = new Set([
  'deepseek', 'claude', 'gpt', 'chatgpt', 'gemini', 'gemma',
  'qwen', 'qvq', 'qwq', 'wan', 'wanx', 'llama',
  'mixtral', 'codestral', 'devstral', 'pixtral',
  'kimi', 'moonshot', 'glm', 'chatglm', 'minimax', 'grok',
  'nemotron', 'seedance', 'seedream', 'doubao',
  'longcat', 'hunyuan', 'ernie', 'kling', 'conatus', 'jev', 'mimo',
]);
export function modelDeveloper(model: ModelIdentityInput): ProviderIdentity | undefined {
  for (const source of [model.upstream_model, model.id, model.catalog?.name]) {
    if (!source?.trim()) continue;
    const parts = source.trim().toLowerCase().split('/').filter(Boolean);
    while (parts.length > 1 && routingNamespaces.has(parts[0])) parts.shift();
    const candidate = parts.join('/');
    if (!candidate || routingNamespaces.has(candidate)) continue;
    for (let index = parts.length - 1; index >= 0; index -= 1) {
      const segment = parts[index];
      if (routingNamespaces.has(segment)) continue;
      if (matchesAliasPrefix(segment, 'conatus')) return providers.find(provider => provider.id === 'qiniu');
      const known = identifyProvider(segment);
      if (known && !distributorIds.has(known.id)) return known;
    }
    const basename = parts[parts.length - 1] ?? '';
    for (const token of basename.split(/[-_.: ]+/)) {
      const clean = token.replace(/\d.*$/, '');
      if (token === 'conatus' || clean === 'conatus') return providers.find(provider => provider.id === 'qiniu');
      if (modelFamilyTokens.has(token) || (clean.length >= 3 && modelFamilyTokens.has(clean))) {
        const known = identifyProvider(token);
        if (known && !distributorIds.has(known.id)) return known;
      }
    }
  }
  // An arbitrary alias prefix is not evidence of a model developer.
  return undefined;
}
export function modelIdentity(model: ModelIdentityInput): ProviderIdentity {
  return modelDeveloper(model) ?? { id: 'other', name: 'Other models' };
}
export function modelProviderName(model: { provider_name?: string | null }): string | undefined {
  return model.provider_name?.trim() || undefined;
}
export function connectionIdentity(vendor: { name: string; api_base: string; adapter: string }): ProviderIdentity {
  let host = '';
  try { host = new URL(vendor.api_base).hostname.toLowerCase(); } catch { /* Invalid endpoints keep the neutral mark. */ }
  const domains: Record<string, string> = { 'openai.com': 'openai', 'anthropic.com': 'anthropic', 'openrouter.ai': 'openrouter', 'wecitytech.com': 'fastrouter', 'babelark.ai': 'babelark', 'deepseek.com': 'deepseek', 'qianwenaiapi.com': 'qwen', 'qwencloudapi.com': 'qwen', 'maas.aliyuncs.com': 'qwen', 'dashscope.aliyuncs.com': 'qwen', 'dashscope-intl.aliyuncs.com': 'qwen', 'googleapis.com': 'google', 'typesafe.ai': 'typesafe', 'moonshot.cn': 'moonshot', 'moonshot.ai': 'moonshot', 'mistral.ai': 'mistral', 'bigmodel.cn': 'zai', 'z.ai': 'zai', 'minimax.io': 'minimax', 'minimaxi.com': 'minimax', 'minimax.cn': 'minimax', 'x.ai': 'xai', 'volces.com': 'volcengine', 'qiniu.com': 'qiniu', 'qnaigc.com': 'qiniu' };
  const id = Object.entries(domains).find(([domain]) => host === domain || host.endsWith(`.${domain}`))?.[1];
  return providers.find(provider => provider.id === id) ?? { id: 'custom', name: vendor.adapter === 'openrouter' ? 'OpenRouter-compatible' : 'OpenAI-compatible' };
}

const catalogWords: Record<string, string> = {
  deepseek: 'DeepSeek', qwen: 'Qwen', kimi: 'Kimi', glm: 'GLM', wan: 'Wan', seedance: 'Seedance',
  gemma: 'Gemma', mistral: 'Mistral', conatus: 'Conatus', moonshot: 'Moonshot', gpt: 'GPT',
  claude: 'Claude', gemini: 'Gemini', llama: 'Llama', doubao: 'Doubao', seedream: 'Seedream',
  minimax: 'MiniMax', grok: 'Grok', typesafe: 'TypeSafe', jev: 'Jev', mimo: 'MiMo',
};

function formatCatalogModelSlug(model: string, stripTrailingDate: boolean): string {
  const rawSlug = model.split('/').pop() || model;
  const slug = (stripTrailingDate ? rawSlug.replace(/-(?:20\d{6}|\d{6})$/, '') : rawSlug)
    .replace(/(?<=[a-z])-(\d+)-(\d{1,3})(?=-|$)/gi, '-$1.$2');
  const parts = slug.split(/[-_]/).filter(Boolean);
  if (!model.includes('/') && !identifyProvider(model) && !parts.some(part => part.toLowerCase() in catalogWords)) return model;
  return parts
    .map(part => catalogWords[part.toLowerCase()] ?? part.replace(/^v(\d)/i, 'V$1').replace(/^[a-z]/, char => char.toUpperCase()))
    .join(' ');
}

const catalogPrefixes = new Set([
  ...definitions.flatMap(([, name, , aliases]) => [name.toLowerCase(), ...aliases]),
  '01.ai', 'zhipu', 'zhipu ai',
]);

// Catalogs publish snapshot suffixes as both "Flash 0731" and "Max (0902)".
// Keep the digits intact, including leading zeroes.
export function catalogSnapshot(title: string): string | undefined {
  return title.match(/ (\d{4}|\d{6}|\d{8})$/)?.[1];
}

export function catalogTitleIncludesId(title: string, id: string) {
  return title === id || title.endsWith(`(${id})`);
}

export function catalogTitle(model: ModelIdentityInput | string): string {
  if (typeof model === 'string') {
    return formatCatalogModelSlug(model, true);
  }
  let name = model.catalog?.name?.trim();
  if (name && model.catalog?.name_pinned) return name;
  if (name && name !== model.id && !name.includes('/')) {
    // A distributor and a developer may both prepend their names.
    for (let colon = name.search(/[:：]/); colon > 0; colon = name.search(/[:：]/)) {
      const prefix = name.slice(0, colon).trim();
      const rest = name.slice(colon + 1).trim();
      if (!rest || !catalogPrefixes.has(prefix.toLowerCase())) break;
      name = rest;
    }
    return name.replace(/ \((\d{4}|\d{6}|\d{8})\)$/, ' $1');
  }
  return formatCatalogModelSlug(model.id, true);
}

function variantTitle(model: ModelIdentityInput, base: string) {
  const versioned = formatCatalogModelSlug(model.id, false);
  if (versioned.toLowerCase().startsWith(`${base.toLowerCase()} `)) {
    return `${base}${versioned.slice(base.length)}`;
  }
  const snapshot = model.id.match(/-(\d{4}|\d{6}|\d{8})$/)?.[1];
  return snapshot && !catalogSnapshot(base) ? `${base} ${snapshot}` : base;
}

// Resolve collisions against the whole catalog so filtering never renames a route.
export function catalogTitles(models: readonly ModelIdentityInput[]) {
  const titles = new Map(models.map(model => [model.id, catalogTitle(model)]));
  const duplicates = () => {
    const groups = new Map<string, ModelIdentityInput[]>();
    for (const model of models) {
      const key = (titles.get(model.id) ?? model.id).toLowerCase();
      const group = groups.get(key);
      if (group) group.push(model);
      else groups.set(key, [model]);
    }
    return [...groups.values()].filter(group => group.length > 1);
  };
  for (const group of duplicates()) {
    for (const model of group) titles.set(model.id, variantTitle(model, titles.get(model.id) ?? model.id));
  }
  for (const group of duplicates()) {
    const prefixes = group.map(({ id }) => id.split('/').slice(0, -1).join('/'));
    const slugs = group.map(({ id }) => id.split('/').at(-1) ?? id);
    const qualifiers = [prefixes, slugs].find(parts =>
      parts.every(Boolean) && new Set(parts.map(part => part.toLowerCase())).size === group.length,
    );
    group.forEach(({ id }, index) => {
      const title = titles.get(id) ?? id;
      if (title !== id) titles.set(id, `${title} (${qualifiers?.[index] ?? id})`);
    });
  }
  return titles;
}

export function disambiguatedCatalogTitle(
  model: ModelIdentityInput,
  allModels?: readonly ModelIdentityInput[],
): string {
  const base = catalogTitle(model);
  const key = base.toLowerCase();
  if (!allModels?.some(other => other.id !== model.id && catalogTitle(other).toLowerCase() === key)) return base;
  return catalogTitles(allModels).get(model.id) ?? base;
}
