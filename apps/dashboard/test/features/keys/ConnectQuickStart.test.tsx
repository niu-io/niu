import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import ConnectQuickStart from '@/features/keys/components/ConnectQuickStart';
import { quickStartForKey, quickStartForModel } from '@/features/keys/quick-start';
import type { Model } from '@/shell/dashboard-context';

const baseUrl = 'https://niu.io/v1';
const model: Model = {
  id: 'lab/sample',
  public_catalog: true,
  callable: true,
  capabilities: { chat_completions: true, messages: true, generate_content: true, responses: true },
};
const key = {
  id: 'one', name: 'Scoped', token: 'do-not-copy', revoked: false, expired: false,
  expires_at_ms: null, invocation_allowed: true, allowed_models: [model.id], invocation_protocols: ['content'],
};
const panel = () => screen.getByRole('tabpanel').textContent ?? '';
const tabs = () => screen.getAllByRole('tab').map(tab => tab.textContent);

describe('ConnectQuickStart', () => {
  it('limits copied SDK examples to the exact callable model and protocol grant', async () => {
    const user = userEvent.setup();
    const example = quickStartForKey([{ ...model, id: 'other' }, model], key);
    render(<ConnectQuickStart baseUrl={baseUrl} example={example} />);
    expect(tabs()).toEqual(['cURL', 'Gemini']);
    expect(panel()).toContain('https://niu.io/v1beta/models/lab/sample:generateContent');
    expect(panel()).toMatch(/x-goog-api-key: \$\{NIU_API_KEY:\?Set NIU_API_KEY\}/);
    expect(panel()).toContain('"contents":[{"role":"user","parts":[{"text":"Hello"}]}]');
    await user.click(screen.getByRole('tab', { name: 'Gemini' }));
    expect(panel()).toContain("apiVersion: 'v1beta'");
    expect(panel()).toContain('baseUrl: "https://niu.io"');
    expect(panel()).toContain('model: "lab/sample"');
    await user.click(screen.getByRole('button', { name: 'Copy' }));
    const copied = await navigator.clipboard.readText();
    expect(copied).toContain('process.env.NIU_API_KEY');
    expect(copied).not.toContain(key.token);
  });

  it('uses the environment in every SDK and maps Responses to Codex', async () => {
    const user = userEvent.setup();
    render(<ConnectQuickStart baseUrl={baseUrl} example={quickStartForModel(model)} />);
    expect(panel()).toContain('/v1/chat/completions');
    const expected = [
      ['OpenAI Python', 'os.environ["NIU_API_KEY"]'],
      ['OpenAI JS', 'client.chat.completions.create'],
      ['Anthropic', 'client.messages.create'],
      ['Claude Code', 'ANTHROPIC_API_KEY'],
      ['Codex', 'wire_api="responses"'],
    ];
    for (const [name, snippet] of expected) {
      await user.click(screen.getByRole('tab', { name }));
      expect(panel()).toContain(snippet);
      if (name === 'Codex') {
        expect(panel()).toContain('web_search="disabled"');
        expect(panel()).toContain('env_key="NIU_API_KEY"');
      }
      expect(panel()).toContain('NIU_API_KEY');
      expect(panel()).toContain(model.id);
    }
  });

  it('keeps the suggested output within the effective route limit', async () => {
    const user = userEvent.setup();
    const route = { ...model, max_output_tokens: 32, catalog: { max_completion_tokens: 8192 } };
    render(<ConnectQuickStart baseUrl={baseUrl} example={quickStartForModel(route)} />);
    expect(panel()).toContain('"max_tokens":32');
    await user.click(screen.getByRole('tab', { name: 'Claude Code' }));
    expect(panel()).toContain('CLAUDE_CODE_MAX_OUTPUT_TOKENS=32');
    await user.click(screen.getByRole('tab', { name: 'Gemini' }));
    expect(panel()).toContain('maxOutputTokens: 32');
  });

  it('offers discovery alone when permission or model readiness is missing', () => {
    expect(quickStartForKey([model], { ...key, invocation_allowed: false })).toBeNull();
    expect(quickStartForKey([model], { ...key, revoked: true })).toBeNull();
    expect(quickStartForKey([model], { ...key, expired: true })).toBeNull();
    expect(quickStartForKey([model], { ...key, invocation_protocols: [] })).toBeNull();
    expect(quickStartForKey([model], { ...key, allowed_models: ['other'] })).toBeNull();
    expect(quickStartForModel({ ...model, callable: false })).toBeNull();
    expect(quickStartForModel({ ...model, capabilities: { output_modalities: ['text'] } })).toBeNull();
    render(<ConnectQuickStart baseUrl={baseUrl} example={null} />);
    expect(tabs()).toEqual(['cURL']);
    expect(panel()).toContain('/v1/models');
    expect(panel()).not.toContain(' -d ');
  });

  it('keeps existing video requests on the content-array wire format', async () => {
    const user = userEvent.setup();
    const video = { ...model, capabilities: { video: true } };
    render(<ConnectQuickStart baseUrl={baseUrl} example={quickStartForModel(video)} />);
    for (const name of ['cURL', 'JavaScript', 'Python']) {
      await user.click(screen.getByRole('tab', { name }));
      expect(panel()).toContain('/v1/video/jobs');
      expect(panel()).toContain('"content":[{"type":"text"');
      expect(panel()).not.toContain('"prompt"');
    }
  });
});
