import { useEffect, useRef, useState, type FormEvent } from 'react';
import { ChevronDown } from 'lucide-react';
import { IconServer2 } from '@tabler/icons-react';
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
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import {
  providerLogoIsMonochrome,
  providerLogoPresets,
  providerLogoSource,
} from '@/features/providers/provider-logos';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { peekCachedGet, ProviderRequestError, request } from '../api';
import {
  fetchLatestProviderProfileWithRetry,
  type ProviderProfileSnapshot,
} from './ProviderRenameDialog';

const MAX_AUTO_MERGE_RETRIES = 2;

type MetadataFields = {
  website_url: string;
  description: string;
  logo_url: string;
};

type ConflictingMetadataItem = {
  field: keyof MetadataFields;
  currentValue: string;
};

function normalizeMetadata(profile: ProviderProfileSnapshot): MetadataFields {
  return {
    website_url: (profile.website_url ?? '').trim(),
    description: (profile.description ?? '').trim(),
    logo_url: (profile.logo_url ?? '').trim(),
  };
}

function isValidOptionalHttpUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (trimmed.length > 2048) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === 'http:' || parsed.protocol === 'https:') &&
      Boolean(parsed.hostname) &&
      !parsed.username &&
      !parsed.password
    );
  } catch {
    return false;
  }
}

/**
 * BJ1 / BM1 (.148, .152, 423, 425–426): In-place single-level profile metadata dialog
 * for custom providers. Edits ONLY optional website, description, and logo image URL.
 * Sends ONLY changed fields with `expected_revision` (never display name, never
 * unchanged fields). Applies the same BM1 conflict resolution: auto-merges when only
 * unrelated fields changed, treats already-saved values as success, and compares
 * explicitly only when a field being saved was changed to a different value.
 */
export default function ProviderOptionalMetadataDialog({
  open,
  token,
  providerId,
  onClose,
  onCloseAutoFocus,
  onSaved,
  onKeepCurrent,
}: {
  open: boolean;
  token: string;
  providerId: string;
  onClose: () => void;
  onCloseAutoFocus?: (event: Event) => void;
  onSaved: () => void;
  onKeepCurrent?: (profile: ProviderProfileSnapshot) => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const path = `/api/v1/admin/providers/${encodeURIComponent(providerId)}`;

  const [profile, setProfile] = useState<ProviderProfileSnapshot | null>(null);
  const [websiteUrl, setWebsiteUrl] = useState('');
  const [description, setDescription] = useState('');
  const [logoUrl, setLogoUrl] = useState('');
  const [brokenLogo, setBrokenLogo] = useState(false);
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [conflicts, setConflicts] = useState<ConflictingMetadataItem[]>([]);
  const conflictShownRevisionRef = useRef<number | null>(null);
  const baselineRef = useRef<MetadataFields>({ website_url: '', description: '', logo_url: '' });
  const editedFieldsRef = useRef<Set<keyof MetadataFields>>(new Set());
  const websiteInputRef = useRef<HTMLInputElement>(null);
  const descriptionInputRef = useRef<HTMLTextAreaElement>(null);
  const logoInputRef = useRef<HTMLInputElement>(null);
  const lastEditedSelectionRef = useRef<{
    field: keyof MetadataFields;
    start: number | null;
    end: number | null;
    direction?: 'forward' | 'backward' | 'none';
  } | null>(null);
  const saveController = useRef<AbortController | null>(null);

  function captureFieldSelection(
    field: keyof MetadataFields,
    el: HTMLInputElement | HTMLTextAreaElement | null,
  ) {
    if (!el) return;
    lastEditedSelectionRef.current = {
      field,
      start: el.selectionStart,
      end: el.selectionEnd,
      direction: el.selectionDirection ?? undefined,
    };
  }

  function editableElementFor(field: keyof MetadataFields): HTMLInputElement | HTMLTextAreaElement | null {
    if (field === 'website_url') return websiteInputRef.current;
    if (field === 'description') return descriptionInputRef.current;
    return logoInputRef.current;
  }

  useEffect(() => {
    if (!open) {
      saveController.current?.abort();
      editedFieldsRef.current = new Set();
      setConflicts([]);
      conflictShownRevisionRef.current = null;
      lastEditedSelectionRef.current = null;
      setError('');
      setBusy(false);
      return;
    }
    if (!token || !providerId) return;

    const controller = new AbortController();
    editedFieldsRef.current = new Set();
    setConflicts([]);
    conflictShownRevisionRef.current = null;
    lastEditedSelectionRef.current = null;
    setError('');

    const peeked = peekCachedGet<{ data: ProviderProfileSnapshot }>(token, path)?.data ?? null;
    if (peeked) {
      const normalized = normalizeMetadata(peeked);
      setProfile(peeked);
      baselineRef.current = normalized;
      setWebsiteUrl(normalized.website_url);
      setDescription(normalized.description);
      setLogoUrl(normalized.logo_url);
      setLoading(false);
    } else {
      setLoading(true);
    }

    void fetchLatestProviderProfileWithRetry(token, path, controller.signal)
      .then(data => {
        if (controller.signal.aborted) return;
        const normalized = normalizeMetadata(data);
        setProfile(data);
        baselineRef.current = normalized;
        if (!editedFieldsRef.current.has('website_url')) setWebsiteUrl(normalized.website_url);
        if (!editedFieldsRef.current.has('description')) setDescription(normalized.description);
        if (!editedFieldsRef.current.has('logo_url')) setLogoUrl(normalized.logo_url);
      })
      .catch(reason => {
        if (controller.signal.aborted) return;
        setError(
          reason instanceof Error
            ? reason.message
            : uiT('Could not load provider metadata.', '暂时无法加载资料信息。'),
        );
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });

    return () => {
      controller.abort();
      saveController.current?.abort();
    };
  }, [open, token, providerId, path]);

  useEffect(() => {
    setBrokenLogo(false);
  }, [logoUrl]);

  const proposed: MetadataFields = {
    website_url: websiteUrl.trim(),
    description: description.trim(),
    logo_url: logoUrl.trim(),
  };

  function changedFieldsAgainst(reference: MetadataFields): Array<keyof MetadataFields> {
    const out: Array<keyof MetadataFields> = [];
    if (proposed.website_url !== reference.website_url) out.push('website_url');
    if (proposed.description !== reference.description) out.push('description');
    if (proposed.logo_url !== reference.logo_url) out.push('logo_url');
    return out;
  }

  const currentMetadata = profile ? normalizeMetadata(profile) : null;
  const dirty = Boolean(currentMetadata && changedFieldsAgainst(currentMetadata).length > 0);

  function fieldLabel(field: keyof MetadataFields): string {
    switch (field) {
      case 'website_url':
        return uiT('Website');
      case 'description':
        return uiT('Description');
      case 'logo_url':
        return uiT('Logo image URL', '标志图片地址');
    }
  }

  function finishWithSyncedServerProfile(latest: ProviderProfileSnapshot) {
    window.dispatchEvent(new Event('niu:provider-profile-updated'));
    window.dispatchEvent(new Event('niu:supplier-profile-updated'));
    onKeepCurrent?.(latest);
    onClose();
  }

  function handleDismiss() {
    if (busy) return;
    if (conflicts.length > 0 && profile) {
      finishWithSyncedServerProfile(profile);
      return;
    }
    onClose();
  }

  async function executeSave(confirmedRevision?: number) {
    if (busy || loading || !profile) return;
    if (conflicts.length > 0 && confirmedRevision === undefined) {
      // BO1 (.154): While a conflict is in view, implicit submit (e.g. Enter in input)
      // must NEVER invoke either decision; only explicit button activation may confirm.
      return;
    }
    if (
      confirmedRevision !== undefined &&
      conflictShownRevisionRef.current !== null &&
      confirmedRevision !== conflictShownRevisionRef.current
    ) {
      return;
    }

    const initialChanged = changedFieldsAgainst(baselineRef.current);
    const activeChanged = initialChanged.length > 0
      ? initialChanged
      : changedFieldsAgainst(normalizeMetadata(profile));
    if (activeChanged.length === 0) return;

    if (activeChanged.includes('website_url') && !isValidOptionalHttpUrl(proposed.website_url)) {
      setError(
        uiT(
          'Enter a valid http:// or https:// website URL, or leave it blank.',
          '请输入有效的 http:// 或 https:// 网站链接，或留空。',
        ),
      );
      return;
    }
    if (activeChanged.includes('logo_url') && !isValidOptionalHttpUrl(proposed.logo_url)) {
      setError(
        uiT(
          'Enter a valid http:// or https:// logo URL, or leave it blank.',
          '请输入有效的 http:// 或 https:// 标志图片地址，或留空。',
        ),
      );
      return;
    }

    // BO1 (.152): Capture active or last-edited field + exact selection range so pointer
    // save, keyboard save, or a further conflict returns caret & selection intact.
    if (document.activeElement === websiteInputRef.current) {
      captureFieldSelection('website_url', websiteInputRef.current);
    } else if (document.activeElement === descriptionInputRef.current) {
      captureFieldSelection('description', descriptionInputRef.current);
    } else if (document.activeElement === logoInputRef.current) {
      captureFieldSelection('logo_url', logoInputRef.current);
    }
    const targetField: keyof MetadataFields =
      lastEditedSelectionRef.current?.field ?? activeChanged[0] ?? 'website_url';
    const targetElNow = editableElementFor(targetField);
    const savedSelection = {
      field: targetField,
      start:
        lastEditedSelectionRef.current?.field === targetField
          ? lastEditedSelectionRef.current.start
          : (targetElNow?.selectionStart ?? targetElNow?.value.length ?? 0),
      end:
        lastEditedSelectionRef.current?.field === targetField
          ? lastEditedSelectionRef.current.end
          : (targetElNow?.selectionEnd ?? targetElNow?.value.length ?? 0),
      direction:
        lastEditedSelectionRef.current?.field === targetField
          ? lastEditedSelectionRef.current.direction
          : (targetElNow?.selectionDirection ?? undefined),
    };
    const restoreFocusAndSelection = () => {
      const restore = () => {
        const el = editableElementFor(savedSelection.field);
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
        captureFieldSelection(savedSelection.field, el);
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
      let baseline = { ...baselineRef.current };
      let fieldsToWrite: Array<keyof MetadataFields> = [...activeChanged];

      for (let attempt = 0; attempt <= MAX_AUTO_MERGE_RETRIES; attempt += 1) {
        const latestNormBefore = normalizeMetadata(currentProfile);
        const remainingFields = fieldsToWrite.filter(f => proposed[f] !== latestNormBefore[f]);
        if (remainingFields.length === 0) {
          baselineRef.current = latestNormBefore;
          setConflicts([]);
          conflictShownRevisionRef.current = null;
          window.dispatchEvent(new Event('niu:provider-profile-updated'));
          window.dispatchEvent(new Event('niu:supplier-profile-updated'));
          onSaved();
          onClose();
          return;
        }

        // BM1 (425–426): Send ONLY changed fields with a revision precondition.
        const targetRevision =
          attempt === 0 && confirmedRevision !== undefined
            ? confirmedRevision
            : currentProfile.revision;
        const payload: Record<string, unknown> = {
          expected_revision: targetRevision,
        };
        for (const field of remainingFields) {
          payload[field] = proposed[field];
        }

        try {
          const { data } = await request<{ data: ProviderProfileSnapshot }>(
            token,
            path,
            'PATCH',
            payload,
            controller.signal,
          );
          if (controller.signal.aborted) return;
          setProfile(data);
          baselineRef.current = normalizeMetadata(data);
          setConflicts([]);
          conflictShownRevisionRef.current = null;
          window.dispatchEvent(new Event('niu:provider-profile-updated'));
          window.dispatchEvent(new Event('niu:supplier-profile-updated'));
          onSaved();
          onClose();
          return;
        } catch (reason) {
          if (controller.signal.aborted) return;
          if (!(reason instanceof ProviderRequestError && reason.status === 409)) {
            throw reason;
          }

          const latest = await fetchLatestProviderProfileWithRetry(token, path, controller.signal);
          if (controller.signal.aborted) return;
          currentProfile = latest;
          setProfile(latest);
          const latestNorm = normalizeMetadata(latest);

          // Keep untouched fields aligned with latest server state while preserving edited inputs.
          if (!fieldsToWrite.includes('website_url')) setWebsiteUrl(latestNorm.website_url);
          if (!fieldsToWrite.includes('description')) setDescription(latestNorm.description);
          if (!fieldsToWrite.includes('logo_url')) setLogoUrl(latestNorm.logo_url);

          // Case 1: All intended values are already saved -> treat as success.
          const stillDifferent = fieldsToWrite.filter(f => proposed[f] !== latestNorm[f]);
          if (stillDifferent.length === 0) {
            baselineRef.current = latestNorm;
            setConflicts([]);
            conflictShownRevisionRef.current = null;
            window.dispatchEvent(new Event('niu:provider-profile-updated'));
            window.dispatchEvent(new Event('niu:supplier-profile-updated'));
            onSaved();
            onClose();
            return;
          }

          // Check whether any of the fields being saved were changed on the server to a different value.
          const sameFieldConflicts: ConflictingMetadataItem[] = stillDifferent
            .filter(f => latestNorm[f] !== baseline[f])
            .map(f => ({ field: f, currentValue: latestNorm[f] }));

          // Case 2: Only unrelated fields changed -> safely auto-retry narrow patch.
          if (sameFieldConflicts.length === 0 && attempt < MAX_AUTO_MERGE_RETRIES) {
            fieldsToWrite = stillDifferent;
            baseline = latestNorm;
            baselineRef.current = latestNorm;
            continue;
          }

          // Case 3: Same field(s) changed to different value(s) -> explicit comparison.
          if (sameFieldConflicts.length > 0) {
            baseline = latestNorm;
            baselineRef.current = latestNorm;
            conflictShownRevisionRef.current = latest.revision;
            setConflicts(sameFieldConflicts);
            restoreFocusAndSelection();
            return;
          }

          setError(
            uiT(
              'Another update finished at the same time. Your edits are preserved; try saving again.',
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
          : uiT('Could not save profile details.', '无法保存资料。'),
      );
      restoreFocusAndSelection();
    } finally {
      if (!controller.signal.aborted) setBusy(false);
    }
  }

  function handleFormSubmit(event: FormEvent) {
    event.preventDefault();
    if (conflicts.length > 0) return;
    void executeSave();
  }

  return (
    <Dialog open={open} onOpenChange={next => { if (!next) handleDismiss(); }}>
      <DialogContent className="sm:max-w-md" onCloseAutoFocus={onCloseAutoFocus}>
        <DialogHeader>
          <DialogTitle>{uiT('Edit profile', '编辑资料')}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiT(
              'Optional brand details shown alongside this provider. Display name, keys, and billing remain unchanged.',
              '均为选填项，仅用于展示补充信息，不影响显示名称、密钥与账单。',
            )}
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={handleFormSubmit} className="space-y-4">
          {conflicts.length > 0 && (
            <div
              role="status"
              className="rounded-xl border border-border bg-muted/40 px-4 py-3 text-sm space-y-1"
            >
              <p className="text-xs text-muted-foreground">
                {uiT('Profile was just changed', '资料刚刚被修改')}
              </p>
              {conflicts.map(item => (
                <p key={item.field} className="font-medium text-foreground break-words">
                  {uiF('Current {0}: {1}', [
                    fieldLabel(item.field),
                    item.currentValue || uiT('Empty', '空'),
                  ])}
                </p>
              ))}
            </div>
          )}

          <div className="space-y-2">
            <Label htmlFor="provider-metadata-website">{uiT('Website')}</Label>
            <Input
              ref={websiteInputRef}
              id="provider-metadata-website"
              type="url"
              autoFocus
              maxLength={2048}
              disabled={loading}
              readOnly={busy}
              aria-busy={busy}
              placeholder="https://example.com"
              value={websiteUrl}
              onKeyDown={event => {
                if (event.key === 'Enter' && (conflicts.length > 0 || event.repeat || event.nativeEvent.isComposing)) {
                  event.preventDefault();
                }
              }}
              onSelect={event => captureFieldSelection('website_url', event.currentTarget)}
              onKeyUp={event => captureFieldSelection('website_url', event.currentTarget)}
              onMouseUp={event => captureFieldSelection('website_url', event.currentTarget)}
              onBlur={event => captureFieldSelection('website_url', event.currentTarget)}
              onChange={event => {
                if (busy) return;
                editedFieldsRef.current.add('website_url');
                setWebsiteUrl(event.target.value);
                captureFieldSelection('website_url', event.currentTarget);
                setError('');
              }}
            />
          </div>

          <div className="space-y-2">
            <Label htmlFor="provider-metadata-description">{uiT('Description')}</Label>
            <Textarea
              ref={descriptionInputRef}
              id="provider-metadata-description"
              rows={3}
              maxLength={2000}
              disabled={loading}
              readOnly={busy}
              aria-busy={busy}
              placeholder={uiT('Optional note for team members', '选填，供团队辨认来源')}
              value={description}
              onSelect={event => captureFieldSelection('description', event.currentTarget)}
              onKeyUp={event => captureFieldSelection('description', event.currentTarget)}
              onMouseUp={event => captureFieldSelection('description', event.currentTarget)}
              onBlur={event => captureFieldSelection('description', event.currentTarget)}
              onChange={event => {
                if (busy) return;
                editedFieldsRef.current.add('description');
                setDescription(event.target.value);
                captureFieldSelection('description', event.currentTarget);
                setError('');
              }}
            />
          </div>

          <div className="space-y-3">
            <div className="flex items-start gap-3">
              <div
                className="flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-muted"
                aria-label={uiT('Provider logo preview')}
              >
                {logoUrl.trim() && /^https?:\/\//i.test(logoUrl.trim()) && !brokenLogo ? (
                  <img
                    src={providerLogoSource(logoUrl.trim())}
                    alt={uiT('Provider logo')}
                    className={`size-full object-contain${providerLogoIsMonochrome(logoUrl.trim()) ? ' dark:invert' : ''}`}
                    referrerPolicy="no-referrer"
                    onError={() => setBrokenLogo(true)}
                  />
                ) : (
                  <IconServer2 className="size-5 text-muted-foreground" aria-hidden="true" />
                )}
              </div>
              <div className="min-w-0 flex-1 space-y-2">
                <Label htmlFor="provider-metadata-logo">
                  {uiT('Logo image URL', '标志图片地址')}
                </Label>
                <Input
                  ref={logoInputRef}
                  id="provider-metadata-logo"
                  type="url"
                  maxLength={2048}
                  disabled={loading}
                  readOnly={busy}
                  aria-busy={busy}
                  placeholder={uiT('Leave blank for default logo', '留空使用默认标志')}
                  value={logoUrl}
                  onKeyDown={event => {
                    if (event.key === 'Enter' && (conflicts.length > 0 || event.repeat || event.nativeEvent.isComposing)) {
                      event.preventDefault();
                    }
                  }}
                  onSelect={event => captureFieldSelection('logo_url', event.currentTarget)}
                  onKeyUp={event => captureFieldSelection('logo_url', event.currentTarget)}
                  onMouseUp={event => captureFieldSelection('logo_url', event.currentTarget)}
                  onBlur={event => captureFieldSelection('logo_url', event.currentTarget)}
                  onChange={event => {
                    if (busy) return;
                    editedFieldsRef.current.add('logo_url');
                    setLogoUrl(event.target.value);
                    captureFieldSelection('logo_url', event.currentTarget);
                    setError('');
                  }}
                />
                {brokenLogo && (
                  <p className="text-xs text-muted-foreground">
                    {uiT('The image could not be loaded.')}
                  </p>
                )}
              </div>
            </div>
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="outline" size="sm" disabled={busy || loading}>
                  {providerLogoPresets.find(preset => preset.url === logoUrl.trim())?.name ??
                    (logoUrl.trim() ? uiT('Custom logo') : uiT('Default logo'))}
                  <ChevronDown aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup
                  value={logoUrl.trim()}
                  onValueChange={value => {
                    editedFieldsRef.current.add('logo_url');
                    setLogoUrl(value);
                    setError('');
                  }}
                >
                  <DropdownMenuRadioItem value="">
                    <IconServer2 aria-hidden="true" />
                    {uiT('Default logo')}
                  </DropdownMenuRadioItem>
                  {providerLogoPresets.map(preset => (
                    <DropdownMenuRadioItem key={preset.name} value={preset.url}>
                      <img
                        src={preset.src}
                        alt=""
                        className={`size-4 object-contain${providerLogoIsMonochrome(preset.url) ? ' dark:invert' : ''}`}
                      />
                      {preset.name}
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>

          {error && (
            <p role="alert" className="text-sm text-destructive">
              {uiT(error)}
            </p>
          )}

          <DialogFooter>
            {conflicts.length > 0 && profile ? (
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
                  onClick={() => finishWithSyncedServerProfile(profile)}
                >
                  {uiT('Keep current profile', '保留当前资料')}
                </Button>
                <Button
                  type="button"
                  disabled={busy || loading || !dirty || !profile}
                  onKeyDown={event => {
                    if (event.repeat && (event.key === 'Enter' || event.key === ' ')) {
                      event.preventDefault();
                    }
                  }}
                  onClick={() => {
                    if (profile) void executeSave(profile.revision);
                  }}
                >
                  {busy ? uiT('Saving…') : uiT('Save new profile', '保存新资料')}
                </Button>
              </>
            ) : (
              <>
                <Button type="button" variant="outline" disabled={busy} onClick={handleDismiss}>
                  {uiT('Cancel')}
                </Button>
                <Button
                  type="submit"
                  disabled={busy || loading || !dirty || !profile}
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
