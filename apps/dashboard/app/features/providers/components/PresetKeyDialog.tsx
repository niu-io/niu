import { useEffect, useRef, useState, type FormEvent } from 'react';
import { useLocale } from '@/shell/ui-locale';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import ProviderMark from './ProviderMark';
import {
  connectCustomEndpoint,
  connectPresetKey,
  createIdempotencyKey,
  isBuiltinPresetConnection,
  lookupCredentialJob,
  ProviderRequestError,
  replaceVendorKey,
  request,
  writeMayHaveCommitted,
  type PresetKeyConnectResponse,
  type ProviderConnection,
  type ReplaceKeyResponse,
} from '../api';
import type { ProviderPreset } from '../provider-presets';
import {
  formatDisambiguatedKeyIdentity,
  isExplicitInvalidKeyCode,
  localizeCredentialErrorCode,
} from './key-display';

type ConnectProps = {
  mode: 'connect';
  preset: ProviderPreset;
  providerId?: string;
  token: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onComplete: (result: PresetKeyConnectResponse) => void;
};

type AddCustomProps = {
  mode: 'add-custom';
  providerId: string;
  providerName: string;
  apiBase: string;
  logoUrl?: string;
  token: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onComplete: (result: PresetKeyConnectResponse) => void;
};

type ReplaceProps = {
  mode: 'replace';
  providerName: string;
  preset?: ProviderPreset | null;
  logoUrl?: string;
  connection: ProviderConnection;
  siblings?: ReadonlyArray<ProviderConnection>;
  fallbackOrdinal?: number;
  token: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onComplete: (result: ReplaceKeyResponse) => void;
};

export type PresetKeyDialogProps = ConnectProps | AddCustomProps | ReplaceProps;

function safeExternalUrl(url: string | undefined): string | null {
  if (!url) return null;
  const trimmed = url.trim();
  return /^https:\/\//i.test(trimmed) ? trimmed : null;
}

export default function PresetKeyDialog(props: PresetKeyDialogProps) {
  const { locale, t, format } = useLocale();
  const [apiKey, setApiKey] = useState('');
  const [busy, setBusy] = useState(false);
  const [reconciling, setReconciling] = useState(false);
  const [reconcileNotice, setReconcileNotice] = useState('');
  const [conflictRefreshFailed, setConflictRefreshFailed] = useState(false);
  const [error, setError] = useState('');
  const [liveTarget, setLiveTarget] = useState<ProviderConnection | null>(
    props.mode === 'replace' ? props.connection : null,
  );
  const busyRef = useRef(false);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const abortRef = useRef<AbortController | null>(null);
  const idempotencyKeyRef = useRef<string>(
    createIdempotencyKey(
      props.mode === 'connect'
        ? 'preset-connect'
        : props.mode === 'add-custom'
          ? 'custom-add-key'
          : 'key-replace',
    ),
  );

  // Sync target connection when prop changes.
  useEffect(() => {
    if (props.mode === 'replace') {
      setLiveTarget(props.connection);
    }
  }, [props]);

  // Clear secret and cancel any in-flight read-only reconciliation on unmount.
  useEffect(() => {
    return () => {
      abortRef.current?.abort();
      setApiKey('');
    };
  }, []);

  const replaceFallbackOrdinal = props.mode === 'replace' ? (props.fallbackOrdinal ?? 1) : 1;
  const targetConn = props.mode === 'replace' ? (liveTarget ?? props.connection) : null;
  const targetIsPaused = Boolean(targetConn && !targetConn.enabled);
  // Only show verified official key-acquisition links for genuine built-in presets
  // (never fall back to `website`, API root, or user-configured custom URLs — niu-b5il.44).
  const verifiedPresetForHelp =
    props.mode === 'connect'
      ? props.preset
      : props.mode === 'replace' &&
          props.preset &&
          targetConn &&
          isBuiltinPresetConnection(targetConn, props.preset.id, props.preset.apiBase)
        ? props.preset
        : null;
  const keyHelpUrl = safeExternalUrl(verifiedPresetForHelp?.apiKeyUrl);
  const keyHelpKind = keyHelpUrl ? (verifiedPresetForHelp?.apiKeyUrlKind ?? null) : null;
  const keyIdentity = targetConn
    ? formatDisambiguatedKeyIdentity(
        targetConn,
        props.mode === 'replace' ? (props.siblings ?? []) : [],
        props.mode === 'replace' ? props.providerName : null,
        locale,
        replaceFallbackOrdinal,
      )
    : '';

  function handleClose() {
    if (busyRef.current && !reconciling) return;
    abortRef.current?.abort();
    setApiKey('');
    setError('');
    setReconcileNotice('');
    setConflictRefreshFailed(false);
    setReconciling(false);
    props.onClose();
  }

  function handleKeyChange(nextValue: string) {
    setApiKey(nextValue);
    if (error) setError('');
    if (reconcileNotice) setReconcileNotice('');
    if (conflictRefreshFailed) setConflictRefreshFailed(false);
    // Rotate operation idempotency key on new key input without storing plaintext.
    idempotencyKeyRef.current = createIdempotencyKey(
      props.mode === 'connect'
        ? 'preset-connect'
        : props.mode === 'add-custom'
          ? 'custom-add-key'
          : 'key-replace',
    );
  }

  /**
   * Read-only terminal & progress reconciliation by the exact `Idempotency-Key`
   * via `GET /api/v1/admin/providers/jobs`: covers ALL statuses (`queued`,
   * `running`, `transient_error`, `succeeded`, `failed`, `canceled`, and `404`),
   * NEVER blindly resends a POST write, lets the operator leave safely, and
   * makes failed/superseded/unrecorded states cleanly recoverable.
   */
  async function reconcileByOperationId(idemKey: string): Promise<void> {
    const controller = new AbortController();
    abortRef.current?.abort();
    abortRef.current = controller;
    setReconciling(true);
    setError('');
    setConflictRefreshFailed(false);
    setReconcileNotice(
      t(
        'Checking submission progress… You may leave anytime; background verification continues automatically.',
      ),
    );

    const delays = [450, 1200, 2200];
    let sawNotFoundCount = 0;

    for (let attempt = 0; attempt < delays.length; attempt += 1) {
      if (controller.signal.aborted) return;
      try {
        const result = await lookupCredentialJob(
          props.token,
          props.mode === 'connect'
            ? { operation: 'connect', idempotencyKey: idemKey, preset: props.preset.id }
            : props.mode === 'add-custom'
              ? { operation: 'connect', idempotencyKey: idemKey }
              : {
                  operation: 'replace',
                  idempotencyKey: idemKey,
                  connectionId: targetConn?.id ?? props.connection.id,
                },
          controller.signal,
        );
        const job = result.data;
        const vendor = result.vendor ?? null;

        if (job.status === 'succeeded') {
          setReconciling(false);
          setReconcileNotice('');
          if (props.mode === 'connect' || props.mode === 'add-custom') {
            props.onComplete({
              outcome: 'created',
              data: vendor,
              job,
              job_id: job.id,
              provider_id: job.provider_id ?? undefined,
            });
          } else {
            props.onComplete({ outcome: 'replaced', data: vendor, job, job_id: job.id });
          }
          return;
        }

        if (job.status === 'queued' || job.status === 'running' || job.status === 'transient_error') {
          setReconciling(false);
          setReconcileNotice('');
          if (props.mode === 'connect' || props.mode === 'add-custom') {
            props.onComplete({
              outcome: 'pending_verification',
              data: vendor,
              job,
              job_id: job.id,
              provider_id: job.provider_id ?? undefined,
            });
          } else {
            props.onComplete({
              outcome: 'pending_verification',
              data: vendor,
              job,
              job_id: job.id,
            });
          }
          return;
        }

        if (job.status === 'failed') {
          if (props.mode === 'replace' && vendor) {
            setLiveTarget(vendor);
          }
          const pausedNow = props.mode === 'replace' ? !(vendor ?? targetConn)?.enabled : false;
          setReconciling(false);
          setReconcileNotice('');
          idempotencyKeyRef.current = createIdempotencyKey(
            props.mode === 'connect'
              ? 'preset-connect'
              : props.mode === 'add-custom'
                ? 'custom-add-key'
                : 'key-replace',
          );
          const localized = localizeCredentialErrorCode(job.last_error_code, locale, {
            operation: props.mode === 'replace' ? 'replace' : 'connect',
            paused: pausedNow,
          });
          setError(
            localized ??
              (props.mode === 'replace'
                ? t(
                    pausedNow
                      ? 'Verification failed. This key remains paused and unchanged.'
                      : 'Verification failed. The current key and service state are unchanged.',
                  )
                : t(
                    'The provider rejected this API key; no record was created. Check the key and paste again.',
                  )),
          );
          if (isExplicitInvalidKeyCode(job.last_error_code) || !job.last_error_code) {
            requestAnimationFrame(() => inputRef.current?.focus());
          }
          return;
        }

        if (job.status === 'canceled') {
          if (props.mode === 'replace' && vendor) {
            setLiveTarget(vendor);
          }
          setReconciling(false);
          setReconcileNotice('');
          idempotencyKeyRef.current = createIdempotencyKey(
            props.mode === 'connect'
              ? 'preset-connect'
              : props.mode === 'add-custom'
                ? 'custom-add-key'
                : 'key-replace',
          );
          setError(
            t(
              'This submission was superseded by a newer change. Review the latest state before submitting again.',
            ),
          );
          return;
        }
      } catch (lookupErr) {
        if (controller.signal.aborted) return;
        if (lookupErr instanceof ProviderRequestError && lookupErr.status === 404) {
          sawNotFoundCount += 1;
          if (sawNotFoundCount >= 2) {
            setReconciling(false);
            setReconcileNotice('');
            idempotencyKeyRef.current = createIdempotencyKey(
              props.mode === 'connect'
                ? 'preset-connect'
                : props.mode === 'add-custom'
                  ? 'custom-add-key'
                  : 'key-replace',
            );
            setError(
              t(
                'The server did not record this submission before the connection dropped. You may paste the key and try again.',
              ),
            );
            requestAnimationFrame(() => inputRef.current?.focus());
            return;
          }
        }
      }

      if (attempt < delays.length - 1) {
        await new Promise(resolve => window.setTimeout(resolve, delays[attempt]));
      }
    }

    if (!controller.signal.aborted) {
      setReconcileNotice(
        t(
          'Still waiting for server confirmation. You may leave safely; any accepted verification will continue in the background.',
        ),
      );
    }
  }

  /**
   * On HTTP 409 during replace, automatically refresh the target connection in
   * place: if the underlying credential version/status changed, require explicit
   * confirmation against the updated target; if refresh fails, report the load
   * failure honestly and offer Retry instead of claiming details were refreshed.
   */
  async function reconcileReplaceConflictInPlace() {
    if (props.mode !== 'replace' || !targetConn) return;
    setConflictRefreshFailed(false);
    try {
      const res = await request<{ data: ProviderConnection[] }>(
        props.token,
        '/api/v1/admin/providers/connections',
        'GET',
      );
      const fresh = (res.data ?? []).find(c => c.id === targetConn.id);
      if (!fresh) {
        setError(t('This target key is no longer available.'));
        return;
      }
      const credentialChanged =
        fresh.credential_effective_revision !== targetConn.credential_effective_revision ||
        fresh.credential_hint !== targetConn.credential_hint ||
        fresh.enabled !== targetConn.enabled;
      setLiveTarget(fresh);
      if (credentialChanged) {
        setApiKey('');
        idempotencyKeyRef.current = createIdempotencyKey('key-replace');
        const liveById = new Map((res.data ?? []).map(c => [c.id, c]));
        const knownSiblings = props.siblings ?? [];
        const freshSiblings =
          knownSiblings.length > 0
            ? knownSiblings.map(s => liveById.get(s.id) ?? s)
            : [fresh];
        setError(
          format(
            'Target key was updated in another session ({0}). Review the updated target and confirm again if you still want to replace it.',
            [
              formatDisambiguatedKeyIdentity(
                fresh,
                freshSiblings,
                props.providerName,
                locale,
                replaceFallbackOrdinal,
              ),
            ],
          ),
        );
        requestAnimationFrame(() => inputRef.current?.focus());
      } else {
        setError(t('Target key state changed in another session. Details refreshed in place.'));
      }
    } catch {
      setConflictRefreshFailed(true);
      setError(
        t(
          'Could not reload the latest target key state. Retry or close this dialog to inspect the list.',
        ),
      );
    }
  }

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    const trimmed = apiKey.trim();
    if (!trimmed || busyRef.current || reconciling) return;
    busyRef.current = true;
    setBusy(true);
    setError('');
    setReconcileNotice('');
    setConflictRefreshFailed(false);
    const idemKey = idempotencyKeyRef.current;

    try {
      if (props.mode === 'connect') {
        const result = await connectPresetKey(props.token, props.preset.id, trimmed, {
          providerId: props.providerId,
          idempotencyKey: idemKey,
        });
        if (result.outcome === 'idempotent' && result.job?.status === 'failed') {
          const errCode = result.job.last_error_code;
          if (errCode !== 'region_or_access_restricted') {
            setApiKey('');
          }
          idempotencyKeyRef.current = createIdempotencyKey('preset-connect');
          setError(
            localizeCredentialErrorCode(errCode, locale, { operation: 'connect' }) ??
              t(
                'The provider rejected this API key; no record was created. Check the key and paste again.',
              ),
          );
          if (isExplicitInvalidKeyCode(errCode) || !errCode) {
            requestAnimationFrame(() => inputRef.current?.focus());
          }
          return;
        }
        if (result.outcome === 'idempotent' && result.job?.status === 'canceled') {
          setApiKey('');
          idempotencyKeyRef.current = createIdempotencyKey('preset-connect');
          setError(
            t(
              'This submission was superseded by a newer change. Review the latest state before submitting again.',
            ),
          );
          return;
        }
        setApiKey('');
        props.onComplete(result);
      } else if (props.mode === 'add-custom') {
        // Z1 .84 / .85 (227–230): Single-field API key addition to a saved custom endpoint.
        // Server deduplicates by normalized credential equality and returns `duplicate` cleanly
        // without raw 409 or extra probes.
        const raw = await connectCustomEndpoint(
          props.token,
          {
            api_base: props.apiBase,
            api_key: trimmed,
            provider_id: props.providerId,
          },
          { idempotencyKey: idemKey },
        );
        if (raw.outcome === 'idempotent' && raw.job?.status === 'failed') {
          const errCode = raw.job.last_error_code;
          if (errCode !== 'region_or_access_restricted') {
            setApiKey('');
          }
          idempotencyKeyRef.current = createIdempotencyKey('custom-add-key');
          setError(
            localizeCredentialErrorCode(errCode, locale, { operation: 'connect' }) ??
              t(
                'The provider rejected this API key; no record was created. Check the key and paste again.',
              ),
          );
          if (isExplicitInvalidKeyCode(errCode) || !errCode) {
            requestAnimationFrame(() => inputRef.current?.focus());
          }
          return;
        }
        if (raw.outcome === 'idempotent' && raw.job?.status === 'canceled') {
          setApiKey('');
          idempotencyKeyRef.current = createIdempotencyKey('custom-add-key');
          setError(
            t(
              'This submission was superseded by a newer change. Review the latest state before submitting again.',
            ),
          );
          return;
        }
        setApiKey('');
        const adapted: PresetKeyConnectResponse = {
          outcome: raw.outcome === 'connected' ? 'created' : raw.outcome,
          duplicate: raw.duplicate,
          data: raw.data ?? null,
          job: raw.job ?? null,
          provider_id: raw.provider?.id ?? props.providerId,
        };
        props.onComplete(adapted);
      } else if (targetConn) {
        const result = await replaceVendorKey(
          props.token,
          targetConn.id,
          trimmed,
          targetConn.revision,
          { idempotencyKey: idemKey },
        );
        if (result.outcome === 'idempotent' && result.job?.status === 'failed') {
          if (result.data) setLiveTarget(result.data);
          const pausedNow = result.data ? !result.data.enabled : targetIsPaused;
          const errCode = result.job.last_error_code;
          if (errCode !== 'region_or_access_restricted') {
            setApiKey('');
          }
          idempotencyKeyRef.current = createIdempotencyKey('key-replace');
          setError(
            localizeCredentialErrorCode(errCode, locale, {
              operation: 'replace',
              paused: pausedNow,
            }) ??
              t(
                pausedNow
                  ? 'Verification failed. This key remains paused and unchanged.'
                  : 'Verification failed. The current key and service state are unchanged.',
              ),
          );
          if (isExplicitInvalidKeyCode(errCode) || !errCode) {
            requestAnimationFrame(() => inputRef.current?.focus());
          }
          return;
        }
        if (result.outcome === 'idempotent' && result.job?.status === 'canceled') {
          if (result.data) setLiveTarget(result.data);
          setApiKey('');
          idempotencyKeyRef.current = createIdempotencyKey('key-replace');
          setError(
            t(
              'This submission was superseded by a newer change. Review the latest state before submitting again.',
            ),
          );
          return;
        }
        setApiKey('');
        props.onComplete(result);
      }
    } catch (reason) {
      if (reason instanceof ProviderRequestError && reason.status === 422) {
        const errCode = reason.errorType;
        // Regional policy restriction (HTTP 451): NEVER discard input or claim invalid key.
        if (errCode === 'region_or_access_restricted') {
          setError(
            localizeCredentialErrorCode(errCode, locale, {
              operation: props.mode === 'replace' ? 'replace' : 'connect',
              paused: targetIsPaused,
            }) ??
              t(
                'Provider access is restricted in this deployment region or network policy. This does not indicate an invalid key.',
              ),
          );
        } else {
          setApiKey('');
          idempotencyKeyRef.current = createIdempotencyKey(
            props.mode === 'connect'
              ? 'preset-connect'
              : props.mode === 'add-custom'
                ? 'custom-add-key'
                : 'key-replace',
          );
          const localized = localizeCredentialErrorCode(errCode, locale, {
            operation: props.mode === 'replace' ? 'replace' : 'connect',
            paused: targetIsPaused,
          });
          setError(
            localized ??
              (props.mode === 'replace'
                ? t(
                    targetIsPaused
                      ? 'Verification failed. This key remains paused and unchanged.'
                      : 'Verification failed. The current key and service state are unchanged.',
                  )
                : t(
                    'The provider rejected this API key; no record was created. Check the key and paste again.',
                  )),
          );
          if (isExplicitInvalidKeyCode(errCode) || !errCode) {
            requestAnimationFrame(() => inputRef.current?.focus());
          }
        }
      } else if (reason instanceof ProviderRequestError && reason.status === 409) {
        await reconcileReplaceConflictInPlace();
      } else if (writeMayHaveCommitted(reason)) {
        // Clear plaintext immediately, then reconcile via read-only operation-ID lookup.
        setApiKey('');
        await reconcileByOperationId(idemKey);
      } else {
        setApiKey('');
        idempotencyKeyRef.current = createIdempotencyKey(
          props.mode === 'connect'
            ? 'preset-connect'
            : props.mode === 'add-custom'
              ? 'custom-add-key'
              : 'key-replace',
        );
        setError(
          reason instanceof Error ? t(reason.message) : t('The request could not be completed.'),
        );
        requestAnimationFrame(() => inputRef.current?.focus());
      }
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }

  const title =
    props.mode === 'connect'
      ? props.preset.name
      : props.mode === 'add-custom'
        ? t('Add key')
        : t('Replace key');
  const inputId =
    props.mode === 'connect'
      ? 'preset-api-key-input'
      : props.mode === 'add-custom'
        ? 'custom-add-api-key-input'
        : 'replace-api-key-input';
  const dialogDescription =
    props.mode === 'connect'
      ? format('Paste an API key to verify and connect {0}.', [props.preset.name])
      : props.mode === 'add-custom'
        ? format('Paste an API key to add to {0}.', [props.providerName])
        : format('Verify a new API key before replacing {0} · {1}.', [props.providerName, keyIdentity]);

  return (
    <Dialog open onOpenChange={open => { if (!open) handleClose(); }}>
      <DialogContent
        className="sm:max-w-[440px]"
        onOpenAutoFocus={event => {
          if (inputRef.current && !inputRef.current.disabled) {
            event.preventDefault();
            inputRef.current.focus();
          }
        }}
        onCloseAutoFocus={props.onCloseAutoFocus}
        onInteractOutside={event => {
          if (busy && !reconciling) event.preventDefault();
        }}
        onEscapeKeyDown={event => {
          if (busy && !reconciling) event.preventDefault();
        }}
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2.5 text-base font-semibold">
            {props.mode === 'connect' ? (
              <ProviderMark preset={props.preset} />
            ) : props.mode === 'add-custom' ? (
              <ProviderMark url={props.logoUrl} />
            ) : (
              <ProviderMark preset={props.preset ?? undefined} url={props.logoUrl} />
            )}
            <span className="min-w-0 break-words">{title}</span>
          </DialogTitle>
          <DialogDescription className="sr-only">{dialogDescription}</DialogDescription>
        </DialogHeader>

        <form onSubmit={event => void handleSubmit(event)} className="space-y-4">
          {props.mode === 'add-custom' && (
            <div className="rounded-lg bg-muted/60 px-3.5 py-2.5 text-sm">
              <p className="font-medium text-foreground break-words">{props.providerName}</p>
              <p className="mt-0.5 truncate font-mono text-xs text-muted-foreground">
                {props.apiBase}
              </p>
            </div>
          )}

          {props.mode === 'replace' && targetConn && (
            <div className="rounded-lg bg-muted/60 px-3.5 py-3 text-sm">
              <p className="font-medium text-foreground break-words">
                {props.providerName} · {keyIdentity}
              </p>
              <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                {targetIsPaused
                  ? t(
                      'Only swapped after verification passes; this key remains paused and will not resume automatically.',
                    )
                  : t(
                      'Only swapped after verification passes; the current key continues serving in the meantime.',
                    )}
              </p>
            </div>
          )}

          {reconcileNotice ? (
            <p role="status" className="text-sm leading-relaxed text-muted-foreground">
              {reconcileNotice}
            </p>
          ) : (
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <Label htmlFor={inputId} className="leading-snug">
                  {props.mode === 'replace' ? t('New API key') : t('API key')}
                </Label>
                {keyHelpUrl && keyHelpKind && (
                  <a
                    href={keyHelpUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="text-xs font-medium text-primary hover:underline"
                  >
                    {keyHelpKind === 'guide' ? t('How to get') : t('Get key')}
                  </a>
                )}
              </div>
              <Input
                ref={inputRef}
                id={inputId}
                type="password"
                autoComplete="new-password"
                spellCheck={false}
                autoFocus
                disabled={busy}
                maxLength={8192}
                value={apiKey}
                onChange={event => handleKeyChange(event.target.value)}
                placeholder={t('Paste API key')}
                aria-invalid={Boolean(error)}
                aria-describedby={error ? `${inputId}-error ${inputId}-cost` : `${inputId}-cost`}
              />
              {error && (
                <div
                  id={`${inputId}-error`}
                  role="alert"
                  className="flex flex-wrap items-center justify-between gap-2 text-xs leading-relaxed text-destructive"
                >
                  <span>{error}</span>
                  {conflictRefreshFailed && (
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onClick={() => void reconcileReplaceConflictInPlace()}
                    >
                      {t('Retry')}
                    </Button>
                  )}
                </div>
              )}
              <p id={`${inputId}-cost`} className="text-xs leading-relaxed text-muted-foreground">
                {t('Verified automatically after confirmation; may incur minimal upstream usage.')}
              </p>
            </div>
          )}

          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={busy && !reconciling}
              onClick={handleClose}
            >
              {reconcileNotice ? t('Leave') : t('Cancel')}
            </Button>
            {!reconcileNotice && (
              <Button type="submit" disabled={busy || !apiKey.trim() || conflictRefreshFailed}>
                {busy ? t('Verifying…') : t('Confirm')}
              </Button>
            )}
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
