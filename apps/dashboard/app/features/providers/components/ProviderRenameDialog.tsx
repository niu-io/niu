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
import { cachedGet, peekCachedGet, ProviderRequestError, request } from '../api';
import { isReservedBuiltinBrandName } from '../provider-presets';

export type ProviderProfileSnapshot = {
  slug?: string;
  name: string;
  description: string;
  website_url: string;
  logo_url: string;
  revision: number;
};

const MAX_AUTO_MERGE_RETRIES = 2;
const TRANSIENT_READ_BACKOFF_MS = [120, 300];

function isTransientReadError(reason: unknown): boolean {
  if (reason instanceof ProviderRequestError) {
    return reason.status >= 500 || reason.status === 408 || reason.status === 429;
  }
  return !(reason instanceof DOMException && reason.name === 'AbortError');
}

function waitWithAbort(ms: number, signal: AbortSignal): Promise<boolean> {
  if (signal.aborted) return Promise.resolve(false);
  return new Promise(resolve => {
    const timer = window.setTimeout(() => {
      signal.removeEventListener('abort', onAbort);
      resolve(true);
    }, ms);
    const onAbort = () => {
      window.clearTimeout(timer);
      resolve(false);
    };
    signal.addEventListener('abort', onAbort, { once: true });
  });
}

export async function fetchLatestProviderProfileWithRetry(
  token: string,
  path: string,
  signal: AbortSignal,
): Promise<ProviderProfileSnapshot> {
  let lastError: unknown;
  for (let attempt = 0; attempt <= TRANSIENT_READ_BACKOFF_MS.length; attempt += 1) {
    try {
      const { data } = await cachedGet<{ data: ProviderProfileSnapshot }>(token, path, {
        signal,
        force: true,
      });
      return data;
    } catch (reason) {
      if (signal.aborted) throw reason;
      lastError = reason;
      if (attempt < TRANSIENT_READ_BACKOFF_MS.length && isTransientReadError(reason)) {
        const ok = await waitWithAbort(TRANSIENT_READ_BACKOFF_MS[attempt], signal);
        if (!ok) throw reason;
        continue;
      }
      throw reason;
    }
  }
  throw lastError;
}

/**
 * BJ1 / BM1 (.147, .148, .152, 414–415, 423–424): Single-field display-name editor
 * for custom providers. Sends ONLY `{ name, expected_revision }`. On 409 conflict:
 * - Automatically fetches the authoritative record without touching typed input,
 *   focus, or selection.
 * - Safely auto-retries (bounded) when only unrelated fields changed.
 * - Treats already-saved identical value as success.
 * - Only when two different names exist for the same field, displays the current
 *   saved name above the unchanged proposed name with explicit Keep current vs
 *   Save new confirmation against the exact version shown.
 */
export default function ProviderRenameDialog({
  open,
  token,
  providerId,
  initialName,
  onClose,
  onCloseAutoFocus,
  onRenamed,
  onKeepCurrent,
}: {
  open: boolean;
  token: string;
  providerId: string;
  initialName: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onRenamed: (nextName: string) => void;
  onKeepCurrent?: (currentName: string) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const path = `/api/v1/admin/providers/${encodeURIComponent(providerId)}`;

  const [profile, setProfile] = useState<ProviderProfileSnapshot | null>(null);
  const [name, setName] = useState(initialName);
  const [busy, setBusy] = useState(false);
  const [loadingRevision, setLoadingRevision] = useState(false);
  const [error, setError] = useState('');
  const [conflictCurrentName, setConflictCurrentName] = useState<string | null>(null);
  const conflictShownRevisionRef = useRef<number | null>(null);
  const baselineNameRef = useRef(initialName);
  const initialNameRef = useRef(initialName);
  initialNameRef.current = initialName;
  const userEditedRef = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const lastSelectionRef = useRef<{
    start: number | null;
    end: number | null;
    direction?: 'forward' | 'backward' | 'none';
  }>({ start: null, end: null });
  const saveController = useRef<AbortController | null>(null);

  function captureInputSelection(el: HTMLInputElement | null) {
    if (!el) return;
    lastSelectionRef.current = {
      start: el.selectionStart,
      end: el.selectionEnd,
      direction: el.selectionDirection ?? undefined,
    };
  }

  useEffect(() => {
    if (!open) {
      saveController.current?.abort();
      userEditedRef.current = false;
      setConflictCurrentName(null);
      conflictShownRevisionRef.current = null;
      lastSelectionRef.current = { start: null, end: null };
      setError('');
      setBusy(false);
      return;
    }
    if (!token || !providerId) return;

    const controller = new AbortController();
    const fallbackName = initialNameRef.current;
    userEditedRef.current = false;
    setConflictCurrentName(null);
    conflictShownRevisionRef.current = null;
    setError('');

    const peeked = peekCachedGet<{ data: ProviderProfileSnapshot }>(token, path)?.data ?? null;
    if (peeked) {
      setProfile(peeked);
      setName(peeked.name);
      baselineNameRef.current = peeked.name;
      setLoadingRevision(false);
    } else {
      setName(fallbackName);
      baselineNameRef.current = fallbackName;
      setLoadingRevision(true);
    }

    void fetchLatestProviderProfileWithRetry(token, path, controller.signal)
      .then(data => {
        if (controller.signal.aborted) return;
        setProfile(data);
        baselineNameRef.current = data.name;
        if (!userEditedRef.current) {
          setName(data.name);
        }
      })
      .catch(reason => {
        if (controller.signal.aborted) return;
        setError(
          reason instanceof Error
            ? reason.message
            : uiT('Could not load provider details.', '暂时无法加载供应商名称信息。'),
        );
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoadingRevision(false);
      });

    return () => {
      controller.abort();
      saveController.current?.abort();
    };
  }, [open, token, providerId, path]);

  const trimmed = name.trim();
  const savedName = profile?.name ?? initialName;
  const dirty = trimmed.length > 0 && trimmed !== savedName.trim();

  function finishWithSyncedServerName(currentName: string) {
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    window.dispatchEvent(new Event('niu:supplier-profile-updated'));
    onKeepCurrent?.(currentName);
    onClose();
  }

  function handleDismiss() {
    if (busy) return;
    if (conflictCurrentName !== null) {
      finishWithSyncedServerName(conflictCurrentName);
      return;
    }
    onClose();
  }

  async function executeSave(confirmedRevision?: number) {
    if (busy || loadingRevision || !trimmed) return;
    if (conflictCurrentName !== null && confirmedRevision === undefined) {
      // BO1 (.154): While a conflict is in view, implicit submit (e.g. Enter in input)
      // must NEVER invoke either decision; only explicit decision activation may confirm.
      return;
    }
    if (
      confirmedRevision !== undefined &&
      conflictShownRevisionRef.current !== null &&
      confirmedRevision !== conflictShownRevisionRef.current
    ) {
      return;
    }
    if (isReservedBuiltinBrandName(trimmed)) {
      setError(
        uiT(
          'This name is reserved for an official built-in provider. Choose a distinct display name.',
          '该名称与内置官方供应商重名，请使用其他自定义显示名称。',
        ),
      );
      return;
    }

    // BO1 (.152): Capture the insertion point and full selection from the input (whether
    // submitted via keyboard Enter or pointer click on Save) so a conflict or error
    // always returns focus and selection to the exact spot in the last edited field.
    const elNow = inputRef.current;
    if (elNow && document.activeElement === elNow) {
      captureInputSelection(elNow);
    }
    const savedSelection = {
      start: lastSelectionRef.current.start ?? elNow?.selectionStart ?? name.length,
      end: lastSelectionRef.current.end ?? elNow?.selectionEnd ?? name.length,
      direction: lastSelectionRef.current.direction ?? elNow?.selectionDirection ?? undefined,
    };
    const restoreFocusAndSelection = () => {
      const restore = () => {
        const el = inputRef.current;
        if (!el || !el.isConnected) return;
        el.focus({ preventScroll: true });
        const maxLen = el.value.length;
        const start = Math.min(savedSelection.start ?? maxLen, maxLen);
        const end = Math.min(savedSelection.end ?? maxLen, maxLen);
        try {
          el.setSelectionRange(start, end, savedSelection.direction);
        } catch {
          /* Browser may restrict selection range on some input types. */
        }
        captureInputSelection(el);
      };
      restore();
      window.requestAnimationFrame(restore);
    };

    const controller = new AbortController();
    saveController.current = controller;
    setBusy(true);
    setError('');

    try {
      let currentProfile = profile;
      if (!currentProfile) {
        currentProfile = await fetchLatestProviderProfileWithRetry(token, path, controller.signal);
        if (controller.signal.aborted) return;
        setProfile(currentProfile);
      }

      // If the proposed name already matches the authoritative saved value, succeed without writing.
      if (currentProfile.name.trim() === trimmed) {
        window.dispatchEvent(new Event('niu:provider-profile-updated'));
        window.dispatchEvent(new Event('niu:supplier-profile-updated'));
        onRenamed(currentProfile.name);
        onClose();
        return;
      }

      let baselineName = baselineNameRef.current.trim();
      for (let attempt = 0; attempt <= MAX_AUTO_MERGE_RETRIES; attempt += 1) {
        const targetRevision =
          attempt === 0 && confirmedRevision !== undefined
            ? confirmedRevision
            : currentProfile.revision;
        try {
          const { data } = await request<{ data: ProviderProfileSnapshot }>(
            token,
            path,
            'PATCH',
            { name: trimmed, expected_revision: targetRevision },
            controller.signal,
          );
          if (controller.signal.aborted) return;
          setProfile(data);
          baselineNameRef.current = data.name;
          setConflictCurrentName(null);
          conflictShownRevisionRef.current = null;
          window.dispatchEvent(new Event('niu:provider-profile-updated'));
          window.dispatchEvent(new Event('niu:supplier-profile-updated'));
          onRenamed(data.name);
          onClose();
          return;
        } catch (reason) {
          if (controller.signal.aborted) return;
          if (!(reason instanceof ProviderRequestError && reason.status === 409)) {
            throw reason;
          }

          // BM1 (423): Automatically fetch the authoritative record while preserving
          // typed input, focus, and selection. Never ask the user to reload or copy text.
          const latest = await fetchLatestProviderProfileWithRetry(token, path, controller.signal);
          if (controller.signal.aborted) return;
          currentProfile = latest;
          setProfile(latest);

          // Case 1: Intended name is already saved -> treat as success.
          if (latest.name.trim() === trimmed) {
            baselineNameRef.current = latest.name;
            setConflictCurrentName(null);
            conflictShownRevisionRef.current = null;
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            window.dispatchEvent(new Event('niu:supplier-profile-updated'));
            onRenamed(latest.name);
            onClose();
            return;
          }

          // Case 2: Only unrelated fields changed -> safely auto-retry narrow patch.
          if (latest.name.trim() === baselineName && attempt < MAX_AUTO_MERGE_RETRIES) {
            continue;
          }

          // Case 3: Same field was changed to a different value -> compare explicitly.
          if (latest.name.trim() !== baselineName) {
            baselineName = latest.name.trim();
            baselineNameRef.current = latest.name;
            conflictShownRevisionRef.current = latest.revision;
            setConflictCurrentName(latest.name);
            restoreFocusAndSelection();
            return;
          }

          // Bounded retries exhausted for repeated unrelated concurrent updates.
          setError(
            uiT(
              'Another update finished at the same time. Your text is preserved; try saving again.',
              '刚刚发生了并发更新，你的输入已保留，请重试保存。',
            ),
          );
          restoreFocusAndSelection();
          return;
        }
      }
    } catch (reason) {
      if (controller.signal.aborted) return;
      setError(
        reason instanceof Error
          ? reason.message
          : uiT('Could not save display name.', '无法保存显示名称。'),
      );
      restoreFocusAndSelection();
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  function handleFormSubmit(event: FormEvent) {
    event.preventDefault();
    if (conflictCurrentName !== null) return;
    void executeSave();
  }

  return (
    <Dialog open={open} onOpenChange={next => { if (!next) handleDismiss(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{uiT('Rename display name', '修改显示名称')}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiT(
              'Update only how this provider is displayed. Credentials, endpoints, and billing history stay unchanged.',
              '仅修改显示名称，不改变原接入地址、密钥与账单记录。',
            )}
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={handleFormSubmit} className="space-y-4">
          {conflictCurrentName !== null && (
            <div
              role="status"
              className="rounded-xl border border-border bg-muted/40 px-4 py-3 text-sm space-y-1"
            >
              <p className="text-xs text-muted-foreground">
                {uiT('Name was just changed', '名称刚刚被修改')}
              </p>
              <p className="font-medium text-foreground break-words">
                {uiF('Current name: {0}', [conflictCurrentName])}
              </p>
            </div>
          )}

          <div className="space-y-2">
            <Label htmlFor="provider-rename-display-name">
              {conflictCurrentName !== null ? uiT('New name', '新名称') : uiT('Display name')}
            </Label>
            <Input
              ref={inputRef}
              id="provider-rename-display-name"
              autoFocus
              required
              maxLength={100}
              readOnly={busy}
              aria-busy={busy}
              value={name}
              onKeyDown={event => {
                if (event.key === 'Enter') {
                  // BO1 (.154): During conflict comparison, text input Enter, key repeat,
                  // or IME confirmation must NEVER invoke either decision.
                  if (conflictCurrentName !== null || event.repeat || event.nativeEvent.isComposing) {
                    event.preventDefault();
                  }
                }
              }}
              onSelect={event => captureInputSelection(event.currentTarget)}
              onKeyUp={event => captureInputSelection(event.currentTarget)}
              onMouseUp={event => captureInputSelection(event.currentTarget)}
              onBlur={event => captureInputSelection(event.currentTarget)}
              onChange={event => {
                if (busy) return;
                userEditedRef.current = true;
                setName(event.target.value);
                captureInputSelection(event.currentTarget);
                setError('');
              }}
            />
          </div>

          {error && (
            <p role="alert" className="text-sm text-destructive">
              {uiT(error)}
            </p>
          )}

          <DialogFooter>
            {conflictCurrentName !== null ? (
              <>
                <Button
                  type="button"
                  variant="outline"
                  disabled={busy}
                  onKeyDown={event => {
                    if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
                      event.preventDefault();
                    }
                  }}
                  onClick={() => finishWithSyncedServerName(conflictCurrentName)}
                >
                  {uiT('Keep current name', '保留当前名称')}
                </Button>
                <Button
                  type="button"
                  disabled={busy || loadingRevision || !dirty || !profile}
                  onKeyDown={event => {
                    if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
                      event.preventDefault();
                    }
                  }}
                  onClick={() => {
                    if (profile) void executeSave(profile.revision);
                  }}
                >
                  {busy ? uiT('Saving…') : uiT('Save new name', '保存新名称')}
                </Button>
              </>
            ) : (
              <>
                <Button type="button" variant="outline" disabled={busy} onClick={handleDismiss}>
                  {uiT('Cancel')}
                </Button>
                <Button
                  type="submit"
                  disabled={busy || loadingRevision || !dirty || !profile}
                  onKeyDown={event => {
                    if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
                      event.preventDefault();
                    }
                  }}
                >
                  {busy ? uiT('Saving…') : uiT('Save')}
                </Button>
              </>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
