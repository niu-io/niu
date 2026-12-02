import { useState } from 'react';
import { IconCheck, IconCopy } from '@tabler/icons-react';
import { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useLocale } from '@/shell/ui-locale';

type TargetId = 'claude' | 'codex' | 'cursor' | 'openai' | 'anthropic' | 'gemini' | 'curl';

export function buildQuickStartSnippets({
  origin,
  baseUrl,
  apiKey,
  model,
}: {
  origin: string;
  baseUrl: string;
  apiKey: string;
  model: string;
}): Record<TargetId, string> {
  const safeOrigin = origin.replace(/\/$/, '');
  const safeBase = baseUrl.replace(/\/$/, '');
  const chatModel = model || 'openai/gpt-4o-mini';
  const anthropicModel = model && /claude|anthropic/i.test(model) ? model : 'anthropic/claude-sonnet-4-5';
  const geminiModel = model && /gemini|google/i.test(model) ? model : 'google/gemini-2.5-pro';

  return {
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
    curl: [
      `curl "${safeBase}/chat/completions" \\`,
      `  -H "Authorization: Bearer ${apiKey}" \\`,
      '  -H "Content-Type: application/json" \\',
      `  -d '{"model":"${chatModel}","messages":[{"role":"user","content":"Hello"}]}'`,
    ].join('\n'),
  };
}

export default function ConnectQuickStart({
  apiKey,
  baseUrl,
  model,
}: {
  apiKey?: string;
  baseUrl: string;
  model?: string;
}) {
  const { t } = useLocale();
  const [tab, setTab] = useState<TargetId>('claude');
  const [copiedTab, setCopiedTab] = useState<TargetId | ''>('');
  const [copyFailed, setCopyFailed] = useState(false);

  const origin = baseUrl.replace(/\/v1\/?$/, '');
  const keyText = apiKey?.trim() || '$NIU_API_KEY';
  const snippets = buildQuickStartSnippets({
    origin,
    baseUrl,
    apiKey: keyText,
    model: model ?? '',
  });

  const tabs: Array<{ id: TargetId; label: string }> = [
    { id: 'claude', label: 'Claude Code' },
    { id: 'codex', label: 'Codex' },
    { id: 'cursor', label: 'Cursor' },
    { id: 'openai', label: 'OpenAI SDK' },
    { id: 'anthropic', label: 'Anthropic SDK' },
    { id: 'gemini', label: 'Gemini SDK' },
    { id: 'curl', label: 'cURL' },
  ];

  async function copySnippet(target: TargetId) {
    setCopyFailed(false);
    try {
      await navigator.clipboard.writeText(snippets[target]);
      setCopiedTab(target);
      window.setTimeout(() => setCopiedTab(current => (current === target ? '' : current)), 1800);
    } catch {
      setCopyFailed(true);
    }
  }

  return (
    <PageHeaderTabsTargetContext.Provider value="">
      <div className="key-example space-y-2.5">
        <div className="model-route-example-heading">
          <strong>{t('Quickstart', '快速接入')}</strong>
          <Button type="button" variant="ghost" size="sm" onClick={() => void copySnippet(tab)}>
            {copiedTab === tab ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
            {copiedTab === tab ? t('Copied', '已复制') : t('Copy', '复制')}
          </Button>
        </div>
        <Tabs
          value={tab}
          onValueChange={value => { setTab(value as TargetId); setCopyFailed(false); }}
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
