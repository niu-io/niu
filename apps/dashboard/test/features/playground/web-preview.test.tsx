import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import PlaygroundArtifactResponse from '@/features/playground/components/WebArtifactPreview';
import {
  buildSandboxedPreviewDocument,
  extractPreviewableWebArtifact,
  PREVIEW_CONTENT_SECURITY_POLICY,
  SANDBOX_IFRAME_PERMISSIONS,
} from '@/features/playground/web-preview';

describe('Playground sandboxed HTML/CSS/JS live preview', () => {
  it('extracts a self-contained HTML document and injects strict CSP without allowing author overrides', () => {
    const markdown = [
      'Here is your Snake game:',
      '```html',
      '<!DOCTYPE html>',
      '<html><head><title>Neon Snake</title><meta http-equiv="Content-Security-Policy" content="default-src *"><meta http-equiv="refresh" content="0;url=https://evil.example"><style>canvas{border:1px solid #000}</style></head>',
      '<body><canvas id="game"></canvas><script>console.log("ready")</script></body></html>',
      '```',
    ].join('\n');

    const artifact = extractPreviewableWebArtifact(markdown, 'Snake game');
    expect(artifact).not.toBeNull();
    if (!artifact) return;
    expect(artifact.title).toBe('Neon Snake');
    expect(artifact.filename).toBe('neon-snake.html');
    expect(artifact.autoOpen).toBe(true);
    expect(artifact.srcDoc).toContain(PREVIEW_CONTENT_SECURITY_POLICY);
    expect(artifact.srcDoc).not.toContain('default-src *');
    expect(artifact.srcDoc).not.toContain('evil.example');
    expect(SANDBOX_IFRAME_PERMISSIONS).toBe('allow-scripts');
  });

  it('combines separate HTML, CSS, and JS fenced blocks and strips local external asset links', () => {
    const markdown = [
      '```html',
      '<!DOCTYPE html><html><head><link rel="stylesheet" href="styles.css"></head><body><div id="app"></div><script src="app.js"></script></body></html>',
      '```',
      '```css',
      '#app { color: green; }',
      '```',
      '```js',
      'document.getElementById("app").textContent = "Snake";',
      '```',
    ].join('\n');

    const artifact = extractPreviewableWebArtifact(markdown, 'Snake game');
    expect(artifact).not.toBeNull();
    if (!artifact) return;
    expect(artifact.autoOpen).toBe(true);
    expect(artifact.rawHtml).not.toContain('href="styles.css"');
    expect(artifact.rawHtml).not.toContain('src="app.js"');
    expect(artifact.rawHtml).toContain('#app { color: green; }');
    expect(artifact.rawHtml).toContain('textContent = "Snake"');
  });

  it('defaults tiny explanatory HTML fragments to response mode while keeping preview available', () => {
    const markdown = 'Use a div element:\n```html\n<div class="card">Hello</div>\n```';
    const artifact = extractPreviewableWebArtifact(markdown, 'Div example');
    expect(artifact).not.toBeNull();
    if (!artifact) return;
    expect(artifact.autoOpen).toBe(false);
    expect(buildSandboxedPreviewDocument('<p>Hi</p>')).toContain("default-src 'none'");
  });

  it('ignores unclosed fenced HTML blocks and non-web code responses', () => {
    expect(extractPreviewableWebArtifact('```html\n<!DOCTYPE html><html><body>truncated')).toBeNull();
    expect(extractPreviewableWebArtifact('```python\nprint("hello")\n```')).toBeNull();
  });

  it('renders sandboxed iframe preview, toggles to response markdown, and opens expanded dialog', async () => {
    const user = userEvent.setup();
    const artifact = extractPreviewableWebArtifact(
      '```html\n<!DOCTYPE html><html><head><title>Snake Game</title></head><body><canvas id="c"></canvas></body></html>\n```',
      'Snake game',
    );
    expect(artifact).not.toBeNull();
    if (!artifact) return;

    render(
      <PlaygroundArtifactResponse artifact={artifact} modelLabel="DeepSeek Flash">
        <div className="playground-response">Raw markdown source</div>
      </PlaygroundArtifactResponse>,
    );

    const previewBtn = screen.getByRole('button', { name: 'Preview' });
    const responseBtn = screen.getByRole('button', { name: 'Response' });
    expect(previewBtn.getAttribute('aria-pressed')).toBe('true');
    expect(responseBtn.getAttribute('aria-pressed')).toBe('false');

    const iframe = screen.getByTitle('Live preview for DeepSeek Flash');
    expect(iframe.getAttribute('sandbox')).toBe('allow-scripts');
    expect(iframe.getAttribute('referrerpolicy')).toBe('no-referrer');
    expect(iframe.getAttribute('srcdoc')).toContain('Snake Game');

    await user.click(responseBtn);
    expect(responseBtn.getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByText('Raw markdown source')).toBeTruthy();
    expect(screen.queryByTitle('Live preview for DeepSeek Flash')).toBeNull();

    await user.click(previewBtn);
    expect(screen.getByTitle('Live preview for DeepSeek Flash')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Expand' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('Snake Game')).toBeTruthy();
    expect(within(dialog).getByTitle('Live preview').getAttribute('sandbox')).toBe('allow-scripts');
    expect(screen.queryByTitle('Live preview for DeepSeek Flash')).toBeNull();
  });
});
