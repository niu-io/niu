import openrouter from '@/assets/providers/openrouter.svg';
import fastrouter from '@/assets/providers/fastrouter.png';
import babelark from '@/assets/providers/babelark.png';
import qiniu from '@/assets/providers/qiniu-color.svg';
import deepseek from '@/assets/providers/deepseek-color.svg';
import gemini from '@/assets/providers/gemini-color.svg';
import typesafe from '@/assets/providers/typesafe.svg';
import openai from '@/assets/providers/openai.svg';
import anthropic from '@/assets/providers/anthropic.svg';
import qwen from '@/assets/providers/qwen-color.svg';
import zai from '@/assets/providers/zai.svg';
import volcengine from '@/assets/providers/volcengine-color.svg';
import minimax from '@/assets/providers/minimax-color.svg';
import type { ProviderServiceDescriptor } from '@niu-io/sdk';
import type { ProviderAdapter, ProviderIntegrationType } from './api';

/** Only brand presentation and bilingual lookup aliases are bundled; connection instructions come from the backend registry. */
const brands: Record<string, {logo?: string; monochrome?: boolean; modelFamily?: string; searchAliases?: string[]}> = {
  openrouter: {logo: openrouter, monochrome: true, searchAliases: ['openrouter', '聚合', '路由']},
  fastrouter: {logo: fastrouter, searchAliases: ['fastrouter']},
  babelark: {logo: babelark, searchAliases: ['babelark', '巴别']},
  qiniu: {logo: qiniu, searchAliases: ['qiniu', '七牛', '七牛云']},
  deepseek: {logo: deepseek, modelFamily: 'DeepSeek', searchAliases: ['deepseek', '深度求索']},
  google: {logo: gemini, modelFamily: 'Gemini', searchAliases: ['google', '谷歌', 'google ai studio', 'gemini', '双子座']},
  typesafe: {logo: typesafe, monochrome: true, modelFamily: 'Jev', searchAliases: ['typesafe', 'typesafeai', 'jev', 'system one', 'systemone', '系统一', '判断']},
  openai: {logo: openai, monochrome: true, modelFamily: 'GPT / o-series', searchAliases: ['openai', 'gpt', 'chatgpt']},
  anthropic: {logo: anthropic, monochrome: true, modelFamily: 'Claude', searchAliases: ['anthropic', 'claude', '克劳德']},
  qwen: {logo: qwen, modelFamily: 'Qwen', searchAliases: ['qwen', 'qianwen', 'qianwenai', '千问', '千问平台', '千问ai平台', '通义', '通义千问', '百炼', '阿里云', 'dashscope', '国内']},
  'qwen-intl': {logo: qwen, modelFamily: 'Qwen', searchAliases: ['qwen', 'qwencloud', 'qianwen', '千问', '千问国际', '国际', '海外', 'alibaba', 'dashscope-intl']},
  glm: {logo: zai, monochrome: true, modelFamily: 'GLM', searchAliases: ['glm', '智谱', 'zhipu', 'bigmodel', 'z.ai']},
  volcengine: {logo: volcengine, searchAliases: ['volcengine', '火山', '火山引擎', '豆包', '方舟', 'ark', 'doubao']},
  minimax: {logo: minimax, modelFamily: 'MiniMax', searchAliases: ['minimax', '海螺']},
  'minimax-cn': {logo: minimax, modelFamily: 'MiniMax', searchAliases: ['minimax', '海螺', '国内']},
};
export type ProviderPreset = {
  id: string;
  name: string;
  adapter: ProviderAdapter;
  apiBase: string;
  website: string;
  logo?: string;
  monochrome?: boolean;
  modelFamily?: string;
  integration: ProviderIntegrationType;
  searchAliases: string[];
};
export function providerPreset(descriptor: ProviderServiceDescriptor): ProviderPreset {
  const brand = brands[descriptor.id];
  return {
    id: descriptor.id,
    name: descriptor.name,
    adapter: descriptor.protocol,
    apiBase: descriptor.api_base,
    website: descriptor.website,
    integration: descriptor.id,
    logo: brand?.logo,
    monochrome: brand?.monochrome,
    modelFamily: brand?.modelFamily,
    searchAliases: brand?.searchAliases ?? [],
  };
}

/** Bilingual search across brand name, preset ID, protocol, and localized aliases (e.g. "谷歌" -> Google AI Studio). */
export function matchesProviderPresetQuery(preset: ProviderPreset, query: string): boolean {
  const normalized = query.trim().toLowerCase();
  if (!normalized) return true;
  if (preset.name.toLowerCase().includes(normalized)) return true;
  if (preset.id.toLowerCase().includes(normalized)) return true;
  if (preset.adapter.toLowerCase().includes(normalized)) return true;
  return preset.searchAliases.some(alias => alias.toLowerCase().includes(normalized));
}

/** Detect Qwen Token Plan subscription keys (`sk-sp-`) pasted against a pay-as-you-go Qwen endpoint. */
export function isQwenTokenPlanKeyMismatch(
  apiKey: string,
  apiBase?: string | null,
  integrationOrPresetId?: string | null,
): boolean {
  const trimmed = apiKey.trim();
  if (!trimmed.startsWith('sk-sp-')) return false;
  const base = (apiBase ?? '').trim().toLowerCase();
  const id = (integrationOrPresetId ?? '').trim().toLowerCase();
  if (base.includes('token-plan.') || base.includes('coding.')) return false;
  return (
    id === 'qwen' ||
    id === 'qwen-intl' ||
    base.includes('qianwenaiapi.com') ||
    base.includes('qwencloudapi.com') ||
    base.includes('dashscope') ||
    base.includes('maas.aliyuncs.com')
  );
}

/** Return the matching Qwen Token Plan OpenAI-compatible endpoint for compliant self-use hints. */
export function qwenTokenPlanEndpointFor(
  apiBase?: string | null,
  integrationOrPresetId?: string | null,
): string {
  const base = (apiBase ?? '').trim().toLowerCase();
  const id = (integrationOrPresetId ?? '').trim().toLowerCase();
  if (id === 'qwen-intl' || base.includes('qwencloudapi.com') || base.includes('dashscope-intl')) {
    return 'https://token-plan.maas.qwencloudapi.com/compatible-mode/v1';
  }
  return 'https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1';
}
