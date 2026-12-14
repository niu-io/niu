import { useState } from 'react';
import { Link } from 'react-router';
import { IconCheck, IconCopy, IconExternalLink } from '@tabler/icons-react';
import McpIcon from '@/components/McpIcon';
import { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { SidebarMenuButton } from '@/components/ui/sidebar';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Textarea } from '@/components/ui/textarea';
import { useLocale } from './ui-locale';

const rawVersion = (import.meta.env.VITE_NIU_VERSION || '0.4.13').replace(/^v/, '');
const mcpPackage = `https://github.com/niu-io/niu/releases/download/v${rawVersion}/niu-io-mcp-${rawVersion}.tgz`;

type AgentTab = 'agent' | 'mcp' | 'claude' | 'codex' | 'cursor';

export default function AgentConnection({
  sidebar = false,
  variant = 'secondary',
  label,
  workspaceSlug,
  className,
}: {
  sidebar?: boolean;
  variant?: 'secondary' | 'outline';
  label?: string;
  workspaceSlug?: string;
  className?: string;
}) {
  const { t } = useLocale();
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<AgentTab>(workspaceSlug ? 'agent' : 'mcp');
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState(false);

  const origin = typeof window !== 'undefined' ? window.location.origin : 'https://niu.io';
  const basePath = import.meta.env.BASE_URL.replace(/\/$/, '');
  const base = `${origin}${basePath}/v1`;
  const rootOrigin = `${origin}${basePath}`;
  const connectHref = workspaceSlug
    ? `/connect?workspace=${encodeURIComponent(workspaceSlug)}`
    : '/connect';

  const snippets: Record<AgentTab, string> = {
    agent: t(
      `Read ${rootOrigin}/llms.txt to connect to my Niu workspace${workspaceSlug ? ` (${workspaceSlug})` : ''}, inspect callable models and pricing, and start a browser-approved device login via POST ${rootOrigin}/api/v1/auth/agents.`,
      `请阅读 ${rootOrigin}/llms.txt，连接到我的 Niu 工作空间${workspaceSlug ? `（${workspaceSlug}）` : ''}，查询当前可用模型与价格，并通过 POST ${rootOrigin}/api/v1/auth/agents 发起浏览器授权登录。`,
    ),
    mcp: t(
      `Install ${mcpPackage} and register niu-mcp as a stdio MCP server in this client with NIU_BASE_URL=${base}.`,
      `请安装 ${mcpPackage}，在当前客户端添加 stdio MCP 服务，启动命令为 niu-mcp，环境变量为 NIU_BASE_URL=${base}。`,
    ),
    claude: [
      '# 1. Install niu-mcp & register in Claude Code',
      `npm install --global ${mcpPackage}`,
      `claude mcp add niu --env NIU_BASE_URL=${base} -- niu-mcp`,
      '',
      '# 2. Route Claude Code inference directly through Niu',
      `export ANTHROPIC_BASE_URL="${rootOrigin}"`,
      'export ANTHROPIC_API_KEY="$NIU_API_KEY"',
    ].join('\n'),
    codex: [
      '# 1. Install niu-mcp & register in Codex',
      `npm install --global ${mcpPackage}`,
      `codex mcp add niu --env NIU_BASE_URL=${base} -- niu-mcp`,
      '',
      '# 2. Route Codex inference directly through Niu',
      `export OPENAI_BASE_URL="${base}"`,
      'export OPENAI_API_KEY="$NIU_API_KEY"',
    ].join('\n'),
    cursor: JSON.stringify(
      {
        mcpServers: {
          niu: {
            command: 'niu-mcp',
            env: {
              NIU_BASE_URL: base,
            },
          },
        },
      },
      null,
      2,
    ),
  };

  const activeSnippet = snippets[tab];
  const entryLabel = label ?? t('Install MCP', '安装 MCP');

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        setOpen(nextOpen);
        setCopied(false);
        setError(false);
      }}
    >
      <DialogTrigger asChild>
        {sidebar ? (
          <SidebarMenuButton tooltip={entryLabel} aria-label={entryLabel}>
            <McpIcon />
            <span className="truncate group-data-[collapsible=icon]:hidden">{entryLabel}</span>
          </SidebarMenuButton>
        ) : (
          <Button
            variant={variant}
            className={className ? `${className} justify-center` : 'justify-start'}
            aria-label={entryLabel}
            title={entryLabel}
          >
            <McpIcon />
            <span>{entryLabel}</span>
          </Button>
        )}
      </DialogTrigger>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader className="text-left">
          <DialogTitle className="flex items-center gap-2">
            <McpIcon className="size-4 shrink-0" />
            <span>{entryLabel}</span>
          </DialogTitle>
          <DialogDescription>
            {t(
              'Copy the installation instructions and paste them into your coding agent.',
              '复制安装说明，粘贴给你的编程助手。',
            )}
          </DialogDescription>
        </DialogHeader>
        <PageHeaderTabsTargetContext.Provider value="">
          <Tabs
            value={tab}
            onValueChange={next => {
              setTab(next as AgentTab);
              setCopied(false);
              setError(false);
            }}
          >
            <TabsList className="h-auto w-full flex-wrap justify-start gap-1">
              <TabsTrigger value="agent" className="text-xs">{t('Agent (llms.txt)', 'Agent 发现')}</TabsTrigger>
              <TabsTrigger value="mcp" className="text-xs">{t('MCP prompt', 'MCP 指令')}</TabsTrigger>
              <TabsTrigger value="claude" className="text-xs">{t('Claude Code', 'Claude Code')}</TabsTrigger>
              <TabsTrigger value="codex" className="text-xs">{t('Codex', 'Codex')}</TabsTrigger>
              <TabsTrigger value="cursor" className="text-xs">{t('Cursor', 'Cursor')}</TabsTrigger>
            </TabsList>
            <TabsContent value={tab} className="mt-2">
              <pre className="model-route-example"><code>{activeSnippet}</code></pre>
            </TabsContent>
          </Tabs>
        </PageHeaderTabsTargetContext.Provider>
        {error && <div className="grid gap-2">
          <p role="alert">{t('Select and copy the instructions below.', '请选择并复制下方安装说明。')}</p>
          <Textarea readOnly aria-label={t('Installation instructions', '安装说明')} value={activeSnippet} />
        </div>}
        <DialogFooter className={workspaceSlug ? 'flex-wrap gap-2 sm:justify-between' : undefined}>
          {workspaceSlug && (
            <Button asChild variant="outline">
              <Link to={connectHref} onClick={() => setOpen(false)}>
                <IconExternalLink size={15} aria-hidden="true" />
                {t('Approve device login', '浏览器授权页面')}
              </Link>
            </Button>
          )}
          <Button
            onClick={() => {
              setCopied(false);
              setError(false);
              void Promise.resolve()
                .then(() => navigator.clipboard.writeText(activeSnippet))
                .then(() => setCopied(true))
                .catch(() => setError(true));
            }}
          >
            {copied ? <IconCheck /> : <IconCopy />}
            {copied ? t('Copied', '已复制') : t('Copy instructions', '复制说明')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
