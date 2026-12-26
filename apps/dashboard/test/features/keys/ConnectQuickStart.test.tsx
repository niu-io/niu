import { describe, expect, it } from 'vitest';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import ConnectQuickStart from '@/features/keys/components/ConnectQuickStart';

describe('ConnectQuickStart', () => {
  it('renders tabbed coding-agent and native SDK snippets (including OpenAI JS & Python) and copies the active snippet', async () => {
    const user = userEvent.setup();
    render(
      <ConnectQuickStart
        apiKey="niu_test_secret_123"
        baseUrl="https://niu.io/v1"
        model="google/gemini-2.5-pro"
      />,
    );

    expect(within(screen.getByRole('tabpanel')).getByText(/ANTHROPIC_BASE_URL="https:\/\/niu\.io"/)).toBeTruthy();
    expect(within(screen.getByRole('tabpanel')).getByText(/ANTHROPIC_API_KEY="niu_test_secret_123"/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'OpenAI Python' }));
    expect(within(screen.getByRole('tabpanel')).getByText(/from openai import OpenAI/)).toBeTruthy();
    expect(within(screen.getByRole('tabpanel')).getByText(/base_url="https:\/\/niu\.io\/v1"/)).toBeTruthy();
    expect(within(screen.getByRole('tabpanel')).getByText(/model="google\/gemini-2\.5-pro"/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'OpenAI JS' }));
    expect(within(screen.getByRole('tabpanel')).getByText(/import OpenAI from 'openai'/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'Anthropic' }));
    expect(within(screen.getByRole('tabpanel')).getByText(/import Anthropic from '@anthropic-ai\/sdk'/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'cURL' }));
    expect(within(screen.getByRole('tabpanel')).getByText(/https:\/\/niu\.io\/v1\/chat\/completions/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'Gemini' }));
    const geminiPanel = screen.getByRole('tabpanel');
    expect(within(geminiPanel).getByText(/GoogleGenAI/)).toBeTruthy();
    expect(within(geminiPanel).getByText(/baseUrl: 'https:\/\/niu\.io'/)).toBeTruthy();
    expect(within(geminiPanel).getByText(/model: 'google\/gemini-2\.5-pro'/)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Copy' }));
    const copied = await navigator.clipboard.readText();
    expect(copied).toContain("model: 'google/gemini-2.5-pro'");
    expect(copied).toContain("apiKey: 'niu_test_secret_123'");
  });

  it('uses an env placeholder when no raw secret is supplied', async () => {
    const user = userEvent.setup();
    render(<ConnectQuickStart baseUrl="https://niu.io/v1" />);
    await user.click(screen.getByRole('tab', { name: 'Codex' }));
    expect(within(screen.getByRole('tabpanel')).getByText(/OPENAI_API_KEY="\$NIU_API_KEY"/)).toBeTruthy();
  });

  it('emits valid POST /v1/video/jobs JSON with content array instead of invalid prompt field', async () => {
    const user = userEvent.setup();
    render(
      <ConnectQuickStart
        kind="video"
        baseUrl="https://niu.io/v1"
        model="fastrouter/seedance"
      />,
    );
    const curl = screen.getByRole('tabpanel').textContent ?? '';
    expect(curl).toContain('https://niu.io/v1/video/jobs');
    expect(curl).toContain('"content":[{"type":"text","text":"A calm mountain lake at sunrise"}]');
    expect(curl).not.toContain('"prompt"');

    await user.click(screen.getByRole('tab', { name: 'Python' }));
    const py = screen.getByRole('tabpanel').textContent ?? '';
    expect(py).toContain('"content": [{"type": "text", "text": "A calm mountain lake at sunrise"}]');
    expect(py).not.toContain('"prompt"');
  });

  it('filters tabs and emits native Gemini /v1beta/models/:generateContent cURL and GoogleGenAI SDK when restricted to Gemini', async () => {
    const user = userEvent.setup();
    render(
      <ConnectQuickStart
        baseUrl="https://staging.niu.io/v1"
        model="google/gemini-4-neon"
        defaultTab="curl"
        preferExactModel
        targets={['curl', 'gemini']}
        curlProtocol="gemini"
      />,
    );

    expect(screen.getAllByRole('tab').map(tab => tab.textContent)).toEqual(['cURL', 'Gemini']);
    expect(screen.queryByRole('tab', { name: 'OpenAI JS' })).toBeNull();
    expect(screen.queryByRole('tab', { name: 'Anthropic' })).toBeNull();
    expect(screen.queryByRole('tab', { name: 'Claude Code' })).toBeNull();

    const curl = screen.getByRole('tabpanel').textContent ?? '';
    expect(curl).toContain('https://staging.niu.io/v1beta/models/google/gemini-4-neon:generateContent');
    expect(curl).toContain('-H "x-goog-api-key: $NIU_API_KEY"');
    expect(curl).toContain('"contents":[{"role":"user","parts":[{"text":"Hello"}]}]');
    expect(curl).not.toContain('/chat/completions');

    await user.click(screen.getByRole('tab', { name: 'Gemini' }));
    const sdk = screen.getByRole('tabpanel').textContent ?? '';
    expect(sdk).toContain("import { GoogleGenAI } from '@google/genai'");
    expect(sdk).toContain("baseUrl: 'https://staging.niu.io'");
    expect(sdk).toContain("model: 'google/gemini-4-neon'");
  });

  it('keeps all 8 standard tabs for generic workspace key setup when no targets filter is supplied', () => {
    render(<ConnectQuickStart baseUrl="https://niu.io/v1" />);
    expect(screen.getAllByRole('tab').map(tab => tab.textContent)).toEqual([
      'cURL',
      'OpenAI JS',
      'OpenAI Python',
      'Anthropic',
      'Gemini',
      'Claude Code',
      'Codex',
      'Cursor',
    ]);
  });
});
