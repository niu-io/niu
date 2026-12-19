import openrouter from '@/assets/providers/openrouter.svg';
import deepseek from '@/assets/providers/deepseek-color.svg';
import qiniu from '@/assets/providers/qiniu-color.svg';
import newapi from '@/assets/providers/newapi-color.svg';
import azure from '@/assets/providers/azure-color.svg';
import aws from '@/assets/providers/aws.svg';
import googlecloud from '@/assets/providers/googlecloud-color.svg';
import openai from '@/assets/providers/openai.svg';
import anthropic from '@/assets/providers/anthropic.svg';
import gemini from '@/assets/providers/gemini-color.svg';
import typesafe from '@/assets/providers/typesafe.svg';
import qwen from '@/assets/providers/qwen-color.svg';
import zai from '@/assets/providers/zai.svg';
import volcengine from '@/assets/providers/volcengine-color.svg';
import minimax from '@/assets/providers/minimax-color.svg';

// Stable, versioned URLs fit the existing persisted logo_url contract. Recognized
// presets render from bundled assets, without a third-party request in the UI.
const upstream = 'https://raw.githubusercontent.com/lobehub/lobe-icons/329f378cbd1a88f45b60cd096b9111ce16f3ea39/packages/static-svg/icons';
export const providerLogoPresets = [
  { name: 'OpenRouter', file: 'openrouter', src: openrouter },
  { name: 'OpenAI', file: 'openai', src: openai },
  { name: 'Anthropic', file: 'anthropic', src: anthropic },
  { name: 'Google Gemini', file: 'gemini-color', src: gemini },
  { name: 'TypeSafe', file: 'typesafe', src: typesafe, url: 'https://typesafe.ai/logo/typesafe.svg' },
  { name: 'Qwen', file: 'qwen-color', src: qwen },
  { name: 'GLM (Z.ai)', file: 'zai', src: zai },
  { name: 'Volcengine', file: 'volcengine-color', src: volcengine },
  { name: 'MiniMax', file: 'minimax-color', src: minimax },
  { name: 'DeepSeek', file: 'deepseek-color', src: deepseek },
  { name: 'Qiniu', file: 'qiniu-color', src: qiniu },
  { name: 'New API', file: 'newapi-color', src: newapi },
  { name: 'Azure', file: 'azure-color', src: azure },
  { name: 'AWS', file: 'aws', src: aws },
  { name: 'Google Cloud', file: 'googlecloud-color', src: googlecloud },
].map(preset => ({ ...preset, url: 'url' in preset && preset.url ? preset.url : `${upstream}/${preset.file}.svg` }));
export const supplierLogoPresets = providerLogoPresets;

export function providerLogoSource(url: string) {
  return providerLogoPresets.find(preset => preset.url === url)?.src ?? url;
}
export const supplierLogoSource = providerLogoSource;

/** Only known monochrome presets invert; custom and colored artwork retain their colors. */
export function providerLogoIsMonochrome(url: string) {
  return providerLogoPresets.some(preset => preset.url === url && ['openrouter', 'openai', 'anthropic', 'typesafe', 'zai', 'aws'].includes(preset.file));
}
