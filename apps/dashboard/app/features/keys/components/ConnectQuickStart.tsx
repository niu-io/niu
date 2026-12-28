import { useEffect, useRef, useState } from 'react';
import { IconCheck, IconCopy } from '@tabler/icons-react';
import { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useLocale } from '@/shell/ui-locale';

import {
  buildQuickStartSnippets, buildVideoQuickStartSnippets, type QuickStart, type Target,
} from '../quick-start';

export default function ConnectQuickStart({ baseUrl, example }: {
  baseUrl: string;
  example: QuickStart | null;
}) {
  const { t } = useLocale();
  const base = baseUrl.replace(/\/$/, '');
  const { model, kind, targets, curlProtocol } = example ?? {
    model: '', kind: 'chat', targets: ['curl'] as Target[], curlProtocol: 'discovery',
  };
  const allStandardTabs: Array<{ id: Target; label: string }> = [
    { id: 'curl', label: 'cURL' },
    { id: 'openai', label: 'OpenAI JS' },
    { id: 'openai-python', label: 'OpenAI Python' },
    { id: 'anthropic', label: 'Anthropic' },
    { id: 'gemini', label: 'Gemini' },
    { id: 'images', label: t('Images', '生图') },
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
      : allStandardTabs.filter(item => targets.includes(item.id));

  const initialTab = tabs[0]?.id ?? 'curl';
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

  const snippets: Record<string, string> = kind === 'video'
    ? buildVideoQuickStartSnippets(base, model)
    : buildQuickStartSnippets(base, model, curlProtocol, example?.outputLimit);

  if (tabs.length === 0) return null;

  const activeTab = tabs.some(item => item.id === tab) && snippets[tab] ? tab : tabs[0].id;
  const target = activeTab === 'curl' ? curlProtocol : activeTab;
  const title = !example ? t('Check available models', '查询可用模型')
    : kind === 'video' ? t('Generate a video with this model', '使用此模型生成视频')
    : target === 'claude' ? t('Use this model in Claude Code', '在 Claude Code 中使用此模型')
    : target === 'codex' ? t('Use this model in Codex', '在 Codex 中使用此模型')
    : target === 'cursor' ? t('Connect Cursor to Niu', '将 Cursor 连接到牛元')
    : target === 'images' ? t('Generate an image', '生成图片')
    : target === 'gemini' ? t('Generate content with this model', '使用此模型生成内容')
    : target === 'anthropic' || target === 'messages' ? t('Send a message with this model', '使用此模型发送消息')
    : target === 'responses' ? t('Create a response with this model', '使用此模型生成响应')
    : target === 'embeddings' ? t('Create an embedding', '生成向量')
    : t('Run a chat completion with this model', '使用此模型进行对话');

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
          <strong>{title}</strong>
          <Button type="button" variant="ghost" size="sm" onClick={() => void copySnippet(activeTab)}>
            {isCopied ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
            {isCopied ? t('Copied', '已复制') : t('Copy', '复制')}
          </Button>
        </div>
        <p className="model-route-example-note px-3">
          {!example && t('No callable model matches the current key permissions. Check the live catalog first. ', '暂无符合当前密钥权限的可用模型，请先查询实时目录。')}
          {t('Set NIU_API_KEY in your environment. The example contains no secret.', '请在环境变量中设置 NIU_API_KEY。示例不含密钥。')}
          {example && <>{' '}{t('Model calls may incur charges.', '调用模型可能产生费用。')}</>}
        </p>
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
