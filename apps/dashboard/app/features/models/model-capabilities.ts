import type { Model } from '@/shell/dashboard-context';
import { modelProtocolSupport } from './generation-capabilities';

// Tags describe explicit catalog metadata, never guesses from a model's name.
export const capabilityGroups = [
  { id: 'protocol', label: 'Supported APIs', options: [
    ['chat', 'Chat Completions'], ['responses', 'Responses API'], ['messages', 'Messages API'],
    ['generateContent', 'Gemini GenerateContent'], ['images', 'Image generation'], ['embeddings', 'Embeddings'],
  ] },
  { id: 'input', label: 'Input modalities', options: [
    ['text', 'Text'], ['image', 'Image'], ['file', 'File'], ['audio', 'Audio'], ['video', 'Video'],
  ] },
  { id: 'output', label: 'Output modalities', options: [
    ['text', 'Text'], ['image', 'Image'], ['audio', 'Audio'], ['video', 'Video'], ['embeddings', 'Embeddings'],
  ] },
  { id: 'features', label: 'Capabilities', options: [
    ['tools', 'Tool calling'], ['structured_outputs', 'Structured output'],
    ['reasoning', 'Reasoning'], ['web_search_options', 'Web search'],
    ['parallel_tool_calls', 'Parallel tool calls'],
  ] },
] as const;

export type CapabilityGroup = typeof capabilityGroups[number]['id'];
export type CapabilitySelection = Record<CapabilityGroup, string[]>;
export const emptyCapabilities = (): CapabilitySelection => ({ protocol: [], input: [], output: [], features: [] });

function nonEmptyStrings(values?: string[] | null): string[] | null {
  return values && values.length > 0 ? values : null;
}

export function capabilityValues(model: Model, group: CapabilityGroup): string[] {
  if (group === 'protocol') {
    const support = modelProtocolSupport(model);
    return capabilityGroups[0].options.filter(([key]) => support[key]).map(([key]) => key);
  }
  if (group === 'input') {
    return (
      nonEmptyStrings(model.catalog?.input_modalities) ??
      nonEmptyStrings(model.capabilities?.input_modalities) ??
      nonEmptyStrings(model.architecture?.input_modalities) ??
      []
    );
  }
  if (group === 'output') {
    const hasNativeGenerateContent =
      model.capabilities?.generate_content === true ||
      model.capabilities?.supports_generate_content === true;
    if (
      model.generation_capabilities?.video === true &&
      model.generation_capabilities.chat === false &&
      !hasNativeGenerateContent
    ) {
      return ['video'];
    }
    return (
      nonEmptyStrings(model.catalog?.output_modalities) ??
      nonEmptyStrings(model.capabilities?.output_modalities) ??
      nonEmptyStrings(model.architecture?.output_modalities) ??
      []
    );
  }
  const parameters = [...(model.catalog?.supported_parameters ?? [])];
  const caps = model.capabilities;
  if (caps) {
    if ((caps.tool_calls === true || caps.supports_tool_calls === true) && !parameters.includes('tools')) {
      parameters.push('tools');
    }
    if (
      (caps.structured_output === true || caps.supports_structured_output === true) &&
      !parameters.includes('structured_outputs')
    ) {
      parameters.push('structured_outputs');
    }
    if (caps.reasoning === true && !parameters.includes('reasoning')) {
      parameters.push('reasoning');
    }
  }
  return parameters.some(value => ['reasoning', 'include_reasoning', 'reasoning_effort'].includes(value))
    ? [...new Set([...parameters, 'reasoning'])]
    : parameters;
}

export function matchesCapabilities(model: Model, selected: CapabilitySelection): boolean {
  // Modalities are alternatives within a group. Required capabilities combine:
  // a tools + structured-output selection needs both on the same model.
  return capabilityGroups.every(group => {
    const values = capabilityValues(model, group.id);
    return group.id === 'features'
      ? selected[group.id].every(value => values.includes(value))
      : !selected[group.id].length || selected[group.id].some(value => values.includes(value));
  });
}

// A group heading already identifies the direction. Standalone tags include it.
export function modelCapabilityTags(model: Model, group?: CapabilityGroup): string[] {
  return capabilityGroups.flatMap(({ id, options }) => {
    if (group && group !== id) return [];
    const values = capabilityValues(model, id);
    return options
      .filter(([value]) => values.includes(value))
      .map(([, label]) => group || id === 'features' || id === 'protocol' ? label : `${label} ${id}`);
  });
}
