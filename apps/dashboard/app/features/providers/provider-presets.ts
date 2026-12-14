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
import type { ProviderAdapter, ProviderIntegrationType } from './api';

/** Only brand presentation is bundled; connection instructions come from the backend registry. */
const brands: Record<string, {logo: string; monochrome?: boolean}> = {
  openrouter: {logo: openrouter, monochrome: true}, fastrouter: {logo: fastrouter},
  babelark: {logo: babelark}, qiniu: {logo: qiniu}, deepseek: {logo: deepseek}, google: {logo: gemini}, openai: {logo: openai, monochrome: true}, anthropic: {logo: anthropic, monochrome: true},
  qwen: {logo: qwen}, glm: {logo: zai, monochrome: true}, volcengine: {logo: volcengine},
  typesafe: {logo: typesafe}, minimax: {logo: minimax}, 'minimax-cn': {logo: minimax},
};
export type ProviderPreset = { id: string; name: string; adapter: ProviderAdapter; apiBase: string; website: string; logo?: string; monochrome?: boolean; integration: ProviderIntegrationType };
export function providerPreset(descriptor: ProviderServiceDescriptor): ProviderPreset {
  return {id:descriptor.id, name:descriptor.name, adapter:descriptor.protocol, apiBase:descriptor.api_base,
    website:descriptor.website, integration:descriptor.id, ...brands[descriptor.id]};
}
