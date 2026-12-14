import { useEffect, useRef, useState, type FormEvent } from 'react';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import {
  connectCustomEndpoint,
  createIdempotencyKey,
  ProviderRequestError,
  type CustomEndpointConnectResponse,
} from '../api';
import { localizeCredentialErrorCode } from './key-display';

/**
 * Single-step custom endpoint dialog (signed design N1 · screens 146–147 / niu-b5il.60).
 * Shows ONLY endpoint URL and API key. Derives readable provider name and unique slug
 * atomically on the server, never leaves an orphan empty provider on failure or cancel,
 * and clears the entered secret immediately whenever the destination URL changes.
 */
export default function CustomEndpointDialog({
  open,
  token,
  initialApiBase = '',
  onClose,
  onCloseAutoFocus,
  onComplete,
}: {
  open: boolean;
  token: string;
  initialApiBase?: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onComplete: (result: CustomEndpointConnectResponse) => void;
}) {
  const { locale, t: uiT } = useUILocale();
  const [apiBase, setApiBase] = useState(initialApiBase);
  const [apiKey, setApiKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const endpointInputRef = useRef<HTMLInputElement | null>(null);
  const keyInputRef = useRef<HTMLInputElement | null>(null);
  const idempotencyKeyRef = useRef<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setApiBase(initialApiBase);
    setApiKey('');
    setError('');
    idempotencyKeyRef.current = null;
  }, [open, initialApiBase]);

  function handleEndpointChange(next: string) {
    // N1 146–147 security invariant: changing destination URL clears any typed secret
    // so a credential can never accidentally be submitted to a different origin.
    if (next !== apiBase && apiKey) {
      setApiKey('');
    }
    setApiBase(next);
    setError('');
    idempotencyKeyRef.current = null;
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const trimmedBase = apiBase.trim();
    const trimmedKey = apiKey.trim();
    if (!/^https?:\/\/\S+$/i.test(trimmedBase)) {
      setError(uiT('Enter a valid endpoint URL starting with https:// or http://.', '请输入以 https:// 或 http:// 开头的有效接口地址。'));
      endpointInputRef.current?.focus();
      return;
    }
    if (!trimmedKey) {
      setError(uiT('Paste an API key to continue.', '请先粘贴 API 密钥。'));
      keyInputRef.current?.focus();
      return;
    }
    if (!idempotencyKeyRef.current) {
      idempotencyKeyRef.current = createIdempotencyKey('custom-connect');
    }
    setBusy(true);
    setError('');
    try {
      const result = await connectCustomEndpoint(
        token,
        { api_base: trimmedBase, api_key: trimmedKey },
        { idempotencyKey: idempotencyKeyRef.current },
      );
      setApiKey('');
      idempotencyKeyRef.current = null;
      onComplete(result);
    } catch (reason) {
      if (reason instanceof ProviderRequestError) {
        const localized = localizeCredentialErrorCode(reason.errorType, locale, {
          operation: 'connect',
        });
        setError(localized ?? uiT(reason.message));
      } else {
        setError(
          reason instanceof Error
            ? uiT(reason.message)
            : uiT('Could not connect this endpoint. Try again.', '暂时无法连接该接口，请重试。'),
        );
      }
    } finally {
      setBusy(false);
    }
  }

  const canSubmit = !busy && apiBase.trim().length > 0 && apiKey.trim().length > 0;

  return (
    <Dialog
      open={open}
      onOpenChange={next => {
        if (!next && !busy) {
          setApiKey('');
          onClose();
        }
      }}
    >
      <DialogContent
        className="sm:max-w-md"
        onOpenAutoFocus={event => {
          event.preventDefault();
          if (initialApiBase.trim()) {
            keyInputRef.current?.focus();
          } else {
            endpointInputRef.current?.focus();
          }
        }}
        onCloseAutoFocus={onCloseAutoFocus}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Add custom endpoint', '添加自定义接口')}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiT('Enter the endpoint URL and API key to connect a custom service.', '输入接口地址与 API 密钥以接入自定义服务。')}
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={event => void handleSubmit(event)} className="space-y-4">
          <div className="space-y-2">
            <Label htmlFor="custom-endpoint-url">{uiT('Endpoint URL', '接口地址')}</Label>
            <Input
              ref={endpointInputRef}
              id="custom-endpoint-url"
              type="url"
              maxLength={2048}
              autoComplete="url"
              spellCheck={false}
              disabled={busy}
              value={apiBase}
              onChange={event => handleEndpointChange(event.target.value)}
              placeholder="https://api.example.com/v1"
            />
          </div>

          <div className="space-y-2">
            <Label htmlFor="custom-endpoint-api-key">{uiT('API key')}</Label>
            <Input
              ref={keyInputRef}
              id="custom-endpoint-api-key"
              type="password"
              autoComplete="off"
              spellCheck={false}
              disabled={busy}
              value={apiKey}
              onChange={event => {
                setApiKey(event.target.value);
                setError('');
                idempotencyKeyRef.current = null;
              }}
              placeholder={uiT('Paste API key')}
            />
          </div>

          {error && (
            <p role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              onClick={() => {
                setApiKey('');
                onClose();
              }}
            >
              {uiT('Cancel')}
            </Button>
            <Button type="submit" disabled={!canSubmit}>
              {busy ? uiT('Connecting…', '正在连接…') : uiT('Confirm', '确认')}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
