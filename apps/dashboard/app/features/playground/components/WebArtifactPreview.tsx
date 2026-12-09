import { useState, type ReactNode } from 'react';
import {
  IconCheck,
  IconCode,
  IconCopy,
  IconDownload,
  IconMaximize,
  IconPlayerPlay,
  IconRefresh,
} from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import {
  SANDBOX_IFRAME_PERMISSIONS,
  type PreviewableWebArtifact,
} from '../web-preview';

function triggerHtmlDownload(filename: string, html: string) {
  const blob = new Blob([html], { type: 'text/html;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function WebArtifactPreviewDialog({
  artifact,
  subtitle,
  open,
  onOpenChange,
}: {
  artifact: PreviewableWebArtifact | null;
  subtitle?: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t: uiT } = useUILocale();
  const [runVersion, setRunVersion] = useState(0);
  const [copied, setCopied] = useState(false);

  async function copyHtml() {
    if (!artifact || !navigator.clipboard?.writeText) return;
    try {
      await navigator.clipboard.writeText(artifact.rawHtml);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard may be blocked in restricted contexts.
    }
  }

  return (
    <Dialog open={open && Boolean(artifact)} onOpenChange={onOpenChange}>
      <DialogContent className="flex h-[min(86dvh,780px)] w-[min(96vw,1040px)] max-w-[min(96vw,1040px)] sm:max-w-[min(96vw,1040px)] flex-col gap-3 overflow-hidden p-5 sm:p-6">
        <DialogHeader className="shrink-0">
          <DialogTitle className="truncate">{artifact?.title ?? uiT('Live preview', '实时预览')}</DialogTitle>
          <DialogDescription>
            {subtitle
              ? `${subtitle} · ${uiT('Sandboxed preview · network requests blocked.', '沙箱安全预览 · 已隔离网络访问。')}`
              : uiT('Sandboxed preview · network requests blocked.', '沙箱安全预览 · 已隔离网络访问。')}
          </DialogDescription>
        </DialogHeader>
        {artifact && (
          <>
            <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
              <p className="text-xs text-muted-foreground">
                {uiT('Click inside the preview to use keyboard controls.', '点击预览区域可使用方向键等键盘控制。')}
              </p>
              <div className="flex flex-wrap items-center gap-1.5">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => setRunVersion(value => value + 1)}
                >
                  <IconRefresh size={14} aria-hidden="true" />
                  <span>{uiT('Reload', '重新运行')}</span>
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => void copyHtml()}
                >
                  {copied ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}
                  <span>{copied ? uiT('Copied') : uiT('Copy HTML', '复制 HTML')}</span>
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => triggerHtmlDownload(artifact.filename, artifact.rawHtml)}
                >
                  <IconDownload size={14} aria-hidden="true" />
                  <span>{uiT('Download')}</span>
                </Button>
              </div>
            </div>
            <div className="playground-artifact-dialog-stage">
              <iframe
                key={runVersion}
                className="playground-artifact-frame"
                title={uiT('Live preview', '实时预览')}
                sandbox={SANDBOX_IFRAME_PERMISSIONS}
                referrerPolicy="no-referrer"
                srcDoc={artifact.srcDoc}
              />
            </div>
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

export default function PlaygroundArtifactResponse({
  artifact,
  modelLabel,
  children,
}: {
  artifact: PreviewableWebArtifact;
  modelLabel: string;
  children: ReactNode;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [mode, setMode] = useState<'preview' | 'response'>(() => (artifact.autoOpen ? 'preview' : 'response'));
  const [runVersion, setRunVersion] = useState(0);
  const [expanded, setExpanded] = useState(false);

  return (
    <div className="playground-artifact">
      <div className="playground-artifact-bar">
        <fieldset className="playground-artifact-modes" aria-label={uiT('Output view', '输出视图')}>
          <Button
            type="button"
            variant="outline"
            size="sm"
            aria-pressed={mode === 'preview'}
            onClick={() => setMode('preview')}
          >
            <IconPlayerPlay size={14} aria-hidden="true" />
            <span>{uiT('Preview', '预览')}</span>
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            aria-pressed={mode === 'response'}
            onClick={() => setMode('response')}
          >
            <IconCode size={14} aria-hidden="true" />
            <span>{uiT('Response', '原文')}</span>
          </Button>
        </fieldset>
        <div className="playground-artifact-tools">
          {mode === 'preview' && (
            <Button
              type="button"
              variant="ghost"
              size="icon-sm"
              aria-label={uiT('Reload preview', '重新运行预览')}
              title={uiT('Reload preview', '重新运行预览')}
              onClick={() => setRunVersion(value => value + 1)}
            >
              <IconRefresh size={15} aria-hidden="true" />
            </Button>
          )}
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={uiT('Download HTML', '下载 HTML')}
            title={uiT('Download HTML', '下载 HTML')}
            onClick={() => triggerHtmlDownload(artifact.filename, artifact.rawHtml)}
          >
            <IconDownload size={15} aria-hidden="true" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => setExpanded(true)}
          >
            <IconMaximize size={14} aria-hidden="true" />
            <span>{uiT('Expand', '放大')}</span>
          </Button>
        </div>
      </div>

      {mode === 'preview' ? (
        <div className="playground-artifact-body">
          <div className="playground-artifact-stage">
            {!expanded && (
              <iframe
                key={runVersion}
                className="playground-artifact-frame"
                title={uiF('Live preview for {0}', [modelLabel])}
                sandbox={SANDBOX_IFRAME_PERMISSIONS}
                referrerPolicy="no-referrer"
                srcDoc={artifact.srcDoc}
              />
            )}
          </div>
          <p className="playground-artifact-caption">
            {uiT(
              'Sandboxed preview · network requests blocked. Click inside to use keyboard controls.',
              '沙箱安全预览 · 已隔离网络访问；点击预览区域可使用方向键等键盘控制。',
            )}
          </p>
        </div>
      ) : (
        children
      )}

      <WebArtifactPreviewDialog
        artifact={artifact}
        subtitle={modelLabel}
        open={expanded}
        onOpenChange={setExpanded}
      />
    </div>
  );
}
