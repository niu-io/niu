import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import ConnectQuickStart from '@/features/keys/components/ConnectQuickStart';

describe('ConnectQuickStart', () => {
  it('renders tabbed coding-agent and native SDK snippets and copies the active snippet', async () => {
    const user = userEvent.setup();
    render(
      <ConnectQuickStart
        apiKey="niu_test_secret_123"
        baseUrl="https://niu.io/v1"
        model="google/gemini-2.5-pro"
      />,
    );

    expect(screen.getByText(/ANTHROPIC_BASE_URL="https:\/\/niu\.io"/)).toBeTruthy();
    expect(screen.getByText(/ANTHROPIC_API_KEY="niu_test_secret_123"/)).toBeTruthy();

    await user.click(screen.getByRole('tab', { name: 'Gemini SDK' }));
    expect(screen.getByText(/GoogleGenAI/)).toBeTruthy();
    expect(screen.getByText(/baseUrl: 'https:\/\/niu\.io'/)).toBeTruthy();
    expect(screen.getByText(/model: 'google\/gemini-2\.5-pro'/)).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Copy' }));
    const copied = await navigator.clipboard.readText();
    expect(copied).toContain("model: 'google/gemini-2.5-pro'");
    expect(copied).toContain("apiKey: 'niu_test_secret_123'");
  });

  it('uses an env placeholder when no raw secret is supplied', async () => {
    const user = userEvent.setup();
    render(<ConnectQuickStart baseUrl="https://niu.io/v1" />);
    await user.click(screen.getByRole('tab', { name: 'Codex' }));
    expect(screen.getByText(/OPENAI_API_KEY="\$NIU_API_KEY"/)).toBeTruthy();
  });
});
