import { useEffect, useRef, useState } from 'react';
import { IconCheck, IconCopy } from '@tabler/icons-react';
import { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useLocale } from '@/shell/ui-locale';

export type QuickStartTargetId =
  | 'curl'
  | 'openai'
  | 'openai-python'
  | 'anthropic'
  | 'gemini'
  | 'claude'
  | 'codex'
  | 'cursor';

export type QuickStartCurlProtocol = 'chat' | 'messages' | 'responses' | 'gemini';

export type VideoQuickStartTargetId = 'curl' | 'js' | 'python';

export function buildVideoQuickStartSnippets({
  baseUrl,
  apiKey,
  model,
}: {
  baseUrl: string;
  apiKey: string;
  model: string;
}): Record<VideoQuickStartTargetId, string> {
  const safeBase = baseUrl.replace(/\/$/, '');
  const videoModel = model || 'seedance/video';
  const payload = {
    model: videoModel,
    content: [{ type: 'text', text: 'A calm mountain lake at sunrise' }],
  };

  return {
    curl: [
      `curl "${safeBase}/video/jobs" \\`,
      `  -H "Authorization: Bearer ${apiKey}" \\`,
      '  -H "Content-Type: application/json" \\',
      `  -d '${JSON.stringify(payload)}'`,
    ].join('\n'),
    js: [
      `const response = await fetch('${safeBase}/video/jobs', {`,
      "  method: 'POST',",
      '  headers: {',
      `    Authorization: 'Bearer ${apiKey}',`,
      "    'Content-Type': 'application/json',",
      '  },',
      `  body: JSON.stringify(${JSON.stringify(payload, null, 2).split('\n').join('\n  ')}),`,
      '});',
      'const job = await response.json();',
      'console.log(job);',
    ].join('\n'),
    python: [
      'import requests',
      '',
      'response = requests.post(',
      `    "${safeBase}/video/jobs",`,
      `    headers={"Authorization": "Bearer ${apiKey}"},`,
      '    json={',
      `        "model": "${videoModel}",`,
      '        "content": [{"type": "text", "text": "A calm mountain lake at sunrise"}],',
      '    },',
      ')',
      'print(response.json())',
    ].join('\n'),
  };
}

function encodeModelPath(model: string): string {
  return model.split('/').map(encodeURIComponent).join('/');
}

export function buildQuickStartSnippets({
  origin,
  baseUrl,
  apiKey,
  model,
  preferExactModel = false,
  curlProtocol = 'chat',
}: {
  origin: string;
  baseUrl: string;
  apiKey: string;
  model: string;
  preferExactModel?: boolean;
  curlProtocol?: QuickStartCurlProtocol;
}): Record<QuickStartTargetId, string> {
  const safeOrigin = origin.replace(/\/$/, '');
  const safeBase = baseUrl.replace(/\/$/, '');
  const chatModel = model || 'openai/gpt-4o-mini';
  const anthropicModel =
    model && (preferExactModel || /claude|anthropic/i.test(model))
      ? model
      : 'anthropic/claude-sonnet-4-5';
  const geminiModel =
    model && (preferExactModel || /gemini|google/i.test(model))
      ? model
      : 'google/gemini-2.5-pro';
  const curlBody = JSON.stringify({
    model: chatModel,
    messages: [{ role: 'user', content: 'Hello' }],
    max_tokens: 64,
  });
  const geminiCurlBody = JSON.stringify({
    contents: [{ role: 'user', parts: [{ text: 'Hello' }] }],
    generationConfig: { maxOutputTokens: 64 },
  });
  const messagesCurlBody = JSON.stringify({
    model: anthropicModel,
    max_tokens: 64,
    messages: [{ role: 'user', content: 'Hello' }],
  });
  const responsesCurlBody = JSON.stringify({
    model: chatModel,
    input: 'Hello',
    max_output_tokens: 64,
  });
  const curlSnippet =
    curlProtocol === 'gemini'
      ? [
          `curl "${safeOrigin}/v1beta/models/${encodeModelPath(geminiModel)}:generateContent" \\`,
          `  -H "x-goog-api-key: ${apiKey}" \\`,
          '  -H "Content-Type: application/json" \\',
          `  -d '${geminiCurlBody}'`,
        ].join('\n')
      : curlProtocol === 'messages'
        ? [
            `curl "${safeOrigin}/v1/messages" \\`,
            `  -H "x-api-key: ${apiKey}" \\`,
            '  -H "anthropic-version: 2023-06-01" \\',
            '  -H "Content-Type: application/json" \\',
            `  -d '${messagesCurlBody}'`,
          ].join('\n')
        : curlProtocol === 'responses'
          ? [
              `curl "${safeBase}/responses" \\`,
              `  -H "Authorization: Bearer ${apiKey}" \\`,
              '  -H "Content-Type: application/json" \\',
              `  -d '${responsesCurlBody}'`,
            ].join('\n')
          : [
              `curl "${safeBase}/chat/completions" \\`,
              `  -H "Authorization: Bearer ${apiKey}" \\`,
              '  -H "Content-Type: application/json" \\',
              `  -d '${curlBody}'`,
            ].join('\n');

  return {
    curl: curlSnippet,
    openai: [
      "import OpenAI from 'openai';",
      '',
      'const client = new OpenAI({',
      `  baseURL: '${safeBase}',`,
      `  apiKey: '${apiKey}',`,
      '});',
      '',
      'const completion = await client.chat.completions.create({',
      `  model: '${chatModel}',`,
      "  messages: [{ role: 'user', content: 'Hello from Niu' }],",
      '});',
    ].join('\n'),
    'openai-python': [
      'from openai import OpenAI',
      '',
      'client = OpenAI(',
      `    base_url="${safeBase}",`,
      `    api_key="${apiKey}",`,
      ')',
      '',
      'completion = client.chat.completions.create(',
      `    model="${chatModel}",`,
      '    messages=[{"role": "user", "content": "Hello from Niu"}],',
      ')',
      'print(completion.choices[0].message.content)',
    ].join('\n'),
    anthropic: [
      "import Anthropic from '@anthropic-ai/sdk';",
      '',
      'const client = new Anthropic({',
      `  baseURL: '${safeOrigin}',`,
      `  apiKey: '${apiKey}',`,
      '});',
      '',
      'const message = await client.messages.create({',
      `  model: '${anthropicModel}',`,
      '  max_tokens: 256,',
      "  messages: [{ role: 'user', content: 'Hello from Niu' }],",
      '});',
    ].join('\n'),
    gemini: [
      "import { GoogleGenAI } from '@google/genai';",
      '',
      'const ai = new GoogleGenAI({',
      `  apiKey: '${apiKey}',`,
      `  httpOptions: { baseUrl: '${safeOrigin}' },`,
      '});',
      '',
      'const response = await ai.models.generateContent({',
      `  model: '${geminiModel}',`,
      "  contents: 'Hello from Niu',",
      '});',
    ].join('\n'),
    claude: [
      '# Claude Code (native Anthropic Messages via x-api-key)',
      `export ANTHROPIC_BASE_URL="${safeOrigin}"`,
      `export ANTHROPIC_API_KEY="${apiKey}"`,
      'claude',
    ].join('\n'),
    codex: [
      '# Codex / OpenAI-compatible CLI',
      `export OPENAI_BASE_URL="${safeBase}"`,
      `export OPENAI_API_KEY="${apiKey}"`,
      'codex',
    ].join('\n'),
    cursor: [
      '# Cursor → Settings → Models → OpenAI API Key',
      `# Override OpenAI Base URL: ${safeBase}`,
      `# API Key: ${apiKey}`,
      '',
      '# Optional .cursor/mcp.json for Niu MCP tools:',
      JSON.stringify(
        {
          mcpServers: {
            niu: {
              command: 'niu-mcp',
              env: { NIU_BASE_URL: safeBase, NIU_API_KEY: apiKey },
            },
          },
        },
        null,
        2,
      ),
    ].join('\n'),
  };
}

export default function ConnectQuickStart({
  apiKey,
  baseUrl,
  model,
  kind = 'chat',
  defaultTab,
  title,
  preferExactModel = false,
  targets,
  curlProtocol = 'chat',
}: {
  apiKey?: string;
  baseUrl: string;
  model?: string;
  kind?: 'chat' | 'video';
  defaultTab?: QuickStartTargetId | VideoQuickStartTargetId;
  title?: string;
  preferExactModel?: boolean;
  targets?: readonly QuickStartTargetId[];
  curlProtocol?: QuickStartCurlProtocol;
}) {
  const { t } = useLocale();
  const origin = baseUrl.replace(/\/v1(?:beta)?\/?$/, '');
  const keyText = apiKey?.trim() || '$NIU_API_KEY';

  const allStandardTabs: Array<{ id: QuickStartTargetId; label: string }> = [
    { id: 'curl', label: 'cURL' },
    { id: 'openai', label: 'OpenAI JS' },
    { id: 'openai-python', label: 'OpenAI Python' },
    { id: 'anthropic', label: 'Anthropic' },
    { id: 'gemini', label: 'Gemini' },
    { id: 'claude', label: 'Claude Code' },
    { id: 'codex', label: 'Codex' },
    { id: 'cursor', label: 'Cursor' },
  ];

  const tabs: Array<{ id: string; label: string }> =
    kind === 'video'
      ? [
          { id: 'curl', label: 'cURL' },
          { id: 'js', label: 'JavaScript' },
          { id: 'python', label: 'Python' },
        ]
      : targets
        ? allStandardTabs.filter(item => targets.includes(item.id))
        : allStandardTabs;

  const preferredInitialTab =
    kind === 'video'
      ? defaultTab === 'js' || defaultTab === 'python'
        ? defaultTab
        : 'curl'
      : (defaultTab ?? 'claude');
  const initialTab = tabs.some(item => item.id === preferredInitialTab)
    ? preferredInitialTab
    : (tabs[0]?.id ?? 'curl');
  const [tab, setTab] = useState<string>(initialTab);
  const [copiedSnippet, setCopiedSnippet] = useState<string>('');
  const [copyFailed, setCopyFailed] = useState(false);
  const copyRevision = useRef(0);
  const copyTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setTab(initialTab);
    setCopiedSnippet('');
    setCopyFailed(false);
  }, [initialTab]);

  useEffect(() => () => {
    copyRevision.current += 1;
    if (copyTimer.current) clearTimeout(copyTimer.current);
  }, []);

  const snippets: Record<string, string> =
    kind === 'video'
      ? buildVideoQuickStartSnippets({
          baseUrl,
          apiKey: keyText,
          model: model ?? '',
        })
      : buildQuickStartSnippets({
          origin,
          baseUrl,
          apiKey: keyText,
          model: model ?? '',
          preferExactModel,
          curlProtocol,
        });

  if (tabs.length === 0) return null;

  const activeTab = tabs.some(item => item.id === tab) && snippets[tab] ? tab : tabs[0].id;
  const activeSnippet = snippets[activeTab];
  const isCopied = copiedSnippet !== '' && copiedSnippet === activeSnippet;

  async function copySnippet(target: string) {
    const snippet = snippets[target];
    const revision = ++copyRevision.current;
    if (copyTimer.current) clearTimeout(copyTimer.current);
    setCopyFailed(false);
    try {
      await navigator.clipboard.writeText(snippet);
      if (copyRevision.current !== revision) return;
      setCopiedSnippet(snippet);
      copyTimer.current = window.setTimeout(() => {
        if (copyRevision.current === revision) setCopiedSnippet('');
      }, 1800);
    } catch {
      if (copyRevision.current !== revision) return;
      setCopyFailed(true);
    }
  }

  return (
    <PageHeaderTabsTargetContext.Provider value="">
      <div className="key-example space-y-2.5">
        <div className="model-route-example-heading">
          <strong>{title ?? t('Quickstart', '快速接入')}</strong>
          <Button type="button" variant="ghost" size="sm" onClick={() => void copySnippet(activeTab)}>
            {isCopied ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
            {isCopied ? t('Copied', '已复制') : t('Copy', '复制')}
          </Button>
        </div>
        <Tabs
          value={activeTab}
          onValueChange={value => { setTab(value); setCopyFailed(false); }}
          className="w-full min-w-0 gap-2 px-3 pb-3"
        >
          <TabsList className="h-auto w-full flex-wrap justify-start gap-1">
            {tabs.map(item => (
              <TabsTrigger key={item.id} value={item.id} className="flex-none text-xs">
                {item.label}
              </TabsTrigger>
            ))}
          </TabsList>
          {tabs.map(item => (
            <TabsContent key={item.id} value={item.id} className="mt-0 w-full min-w-0">
              <pre className="model-route-example w-full min-w-0 overflow-x-auto text-left"><code>{snippets[item.id]}</code></pre>
            </TabsContent>
          ))}
        </Tabs>
        {copyFailed && (
          <p role="alert" className="text-xs text-destructive">
            {t('Clipboard access is unavailable. Select and copy the snippet above.', '无法访问剪贴板，请直接选中上方代码复制。')}
          </p>
        )}
      </div>
    </PageHeaderTabsTargetContext.Provider>
  );
}
