import { useEffect, useRef, useState } from 'react';
import { translateUI, useLocale } from '@/shell/ui-locale';
import { Button } from '@/components/ui/button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import {
  getVendorPauseImpact,
  pauseVendorKey,
  ProviderRequestError,
  type ProviderConnection,
  type ProviderPauseImpact,
} from '../api';
import { formatDisambiguatedKeyIdentity, isZhLocale } from './key-display';

type PauseKeyDialogProps = {
  token: string;
  connection: ProviderConnection;
  siblings?: ReadonlyArray<ProviderConnection>;
  providerName?: string | null;
  fallbackOrdinal?: number;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onPaused: (updated: ProviderConnection, impact: ProviderPauseImpact) => void;
};

export default function PauseKeyDialog({
  token,
  connection,
  siblings = [],
  providerName = null,
  fallbackOrdinal = 1,
  onClose,
  onCloseAutoFocus,
  onPaused,
}: PauseKeyDialogProps) {
  const { locale, t, format } = useLocale();
  const zh = isZhLocale(locale);
  const [impact, setImpact] = useState<ProviderPauseImpact | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [impactChangedNotice, setImpactChangedNotice] = useState(false);
  const [reloadTick, setReloadTick] = useState(0);
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (reloadTick < 0) return;
    const controller = new AbortController();
    setLoading(true);
    setError('');
    setImpactChangedNotice(false);
    void getVendorPauseImpact(token, connection.id, controller.signal)
      .then(result => {
        if (!controller.signal.aborted) {
          setImpact(result.data);
        }
      })
      .catch(reason => {
        if (!controller.signal.aborted) {
          setError(
            reason instanceof Error
              ? translateUI(reason.message, locale)
              : translateUI('Could not check live model impact. Please retry.', locale),
          );
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [token, connection.id, reloadTick, locale]);

  const hasInterruption = Boolean(impact && impact.interrupted_models.length > 0);

  // Cancel is ALWAYS the default focus whenever pausing interrupts models.
  useEffect(() => {
    if (!loading && hasInterruption) {
      requestAnimationFrame(() => cancelBtnRef.current?.focus());
    }
  }, [loading, hasInterruption]);

  async function confirmPause() {
    if (!impact || busy) return;
    setBusy(true);
    setError('');
    setImpactChangedNotice(false);
    try {
      const result = await pauseVendorKey(token, connection.id, {
        expected_revision: impact.revision,
        allow_interruption: impact.interrupted_models.length > 0,
        confirmed_interrupted_models: impact.interrupted_models.map(m => m.model_id),
      });
      onPaused(result.data, impact);
    } catch (reason) {
      if (
        reason instanceof ProviderRequestError &&
        reason.status === 409 &&
        reason.errorType === 'pause_impact_changed' &&
        reason.payload?.impact &&
        typeof reason.payload.impact === 'object'
      ) {
        setImpact(reason.payload.impact as ProviderPauseImpact);
        setImpactChangedNotice(true);
        requestAnimationFrame(() => cancelBtnRef.current?.focus());
      } else if (reason instanceof ProviderRequestError && reason.status === 409) {
        setError(t('Key state changed in another session. Reloading live impact…'));
        setReloadTick(v => v + 1);
      } else {
        setError(
          reason instanceof Error
            ? t(reason.message)
            : t('Could not pause this key. Live service is unchanged.'),
        );
      }
    } finally {
      setBusy(false);
    }
  }

  const keyLabel = formatDisambiguatedKeyIdentity(
    {
      ...connection,
      key_ordinal: impact?.key_ordinal ?? connection.key_ordinal,
      credential_hint: impact?.credential_hint ?? connection.credential_hint,
    },
    siblings,
    providerName,
    locale,
    fallbackOrdinal,
  );
  const interruptedNames = (impact?.interrupted_models ?? []).map(m => m.model_id);
  const takenOverNames = (impact?.taken_over_models ?? []).map(m => m.model_id);

  function formatModelList(names: string[]): string {
    const shown = names.slice(0, 6);
    const sep = zh ? '、' : ', ';
    const base = shown.join(sep);
    if (names.length > shown.length) {
      return format('{0} and {1} more', [base, zh ? names.length : names.length - shown.length]);
    }
    return base;
  }

  return (
    <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}>
      <DialogContent
        className="sm:max-w-[440px]"
        onCloseAutoFocus={onCloseAutoFocus}
        onOpenAutoFocus={event => {
          if (hasInterruption) {
            event.preventDefault();
            cancelBtnRef.current?.focus();
          }
        }}
        onInteractOutside={event => {
          if (busy) event.preventDefault();
        }}
        onEscapeKeyDown={event => {
          if (busy) event.preventDefault();
        }}
      >
        <DialogHeader>
          <DialogTitle>{t('Pause API key')}</DialogTitle>
          <DialogDescription className="pt-1 font-medium text-foreground">
            {keyLabel}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-3 text-sm leading-relaxed">
          {loading ? (
            <p className="text-muted-foreground" role="status">
              {t('Checking live routing and backup key coverage…')}
            </p>
          ) : impact ? (
            <>
              {impactChangedNotice && (
                <p role="alert" className="rounded-md bg-destructive/10 px-3 py-2 text-xs text-destructive">
                  {t(
                    'Backup coverage changed concurrently and live impact was refreshed. Review carefully before confirming.',
                  )}
                </p>
              )}

              {interruptedNames.length > 0 ? (
                <p className="text-foreground">
                  {interruptedNames.length === 1
                    ? format(
                        '{0} has no available backup source and will stop accepting new requests after pausing.',
                        [formatModelList(interruptedNames)],
                      )
                    : format(
                        '{0} have no available backup source and will stop accepting new requests after pausing.',
                        [formatModelList(interruptedNames)],
                      )}
                </p>
              ) : takenOverNames.length > 0 ? (
                <p className="text-foreground">
                  {impact.remaining_active_keys > 0
                    ? impact.remaining_active_keys === 1
                      ? format(
                          '{0} will automatically fail over to {1} remaining active key with no interruption.',
                          [formatModelList(takenOverNames), impact.remaining_active_keys],
                        )
                      : format(
                          '{0} will automatically fail over to {1} remaining active keys with no interruption.',
                          [formatModelList(takenOverNames), impact.remaining_active_keys],
                        )
                    : format(
                        '{0} will be served by alternative eligible routes with no interruption.',
                        [formatModelList(takenOverNames)],
                      )}
                </p>
              ) : (
                <p className="text-muted-foreground">
                  {t(
                    'This key does not exclusively serve any active models. Pausing stops new requests while preserving history.',
                  )}
                </p>
              )}

              {interruptedNames.length > 0 && takenOverNames.length > 0 && (
                <p className="text-xs text-muted-foreground">
                  {takenOverNames.length === 1
                    ? format('{0} other model ({1}) will automatically fail over.', [
                        takenOverNames.length,
                        formatModelList(takenOverNames),
                      ])
                    : format('{0} other models ({1}) will automatically fail over.', [
                        takenOverNames.length,
                        formatModelList(takenOverNames),
                      ])}
                </p>
              )}
            </>
          ) : null}

          {error && (
            <div role="alert" className="flex flex-wrap items-center justify-between gap-2 text-xs text-destructive">
              <span>{error}</span>
              {!impact && (
                <Button type="button" variant="outline" size="sm" onClick={() => setReloadTick(v => v + 1)}>
                  {t('Retry')}
                </Button>
              )}
            </div>
          )}
        </div>

        <DialogFooter>
          <Button
            ref={cancelBtnRef}
            type="button"
            variant="outline"
            disabled={busy}
            onClick={onClose}
          >
            {t('Cancel')}
          </Button>
          <Button
            type="button"
            variant={hasInterruption ? 'destructive' : 'default'}
            disabled={loading || busy || !impact}
            onClick={() => void confirmPause()}
          >
            {busy ? t('Pausing…') : t('Pause')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
