import { useRef, useState, type FormEvent } from 'react';
import { IconPencil, IconShieldCheck as ShieldCheck } from '@tabler/icons-react';
import ModelCosts from './ModelCosts';
import { Link, useParams, useSearchParams } from 'react-router';
import PageHeader from '@/components/PageHeader';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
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
import { request, VendorRequestError } from '@/features/providers/api';
import { invalidateForMutation } from '@/lib/query-cache';
import ConnectGate from '@/shell/ConnectGate';
import { useDashboardContext } from '@/shell/dashboard-context';
import { resolveProvider, useProviderParams } from '@/shell/provider-route';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { workspaceModelsHref } from '@/shell/workspace-route';
import ProvidersView from '@/features/providers/components/ProvidersView';
import ProviderSettings from './ProviderSettings';
import ProviderModelPolicySection from './ProviderModelPolicySection';

export default function ProviderConfigurationPage({
  resolvedProviderId,
}: {
  resolvedProviderId?: string;
}) {
  const { t: uiT } = useUILocale();
  const context = useDashboardContext();
  const [search] = useSearchParams();
  const rawParams = useParams<'providerId' | 'supplierId'>();
  const { providerId, supplierId } = useProviderParams();
  const activeSlugOrId = providerId ?? supplierId ?? '';
  const canonicalId = resolvedProviderId || activeSlugOrId;
  const resolvedProvider = context.providerDirectory
    ? resolveProvider(canonicalId, context.providerDirectory)
    : undefined;
  const rawSegment = rawParams.providerId ?? rawParams.supplierId ?? '';
  const activeSlug =
    resolvedProvider?.slug ||
    (!/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(rawSegment) ? rawSegment : '');

  const [renameOpen, setRenameOpen] = useState(false);
  const [renameValue, setRenameValue] = useState('');
  const [renameRevision, setRenameRevision] = useState<number>(1);
  const [renameProfileMeta, setRenameProfileMeta] = useState<{ description: string; website_url: string; logo_url: string }>({
    description: '',
    website_url: '',
    logo_url: '',
  });
  const [renameLoading, setRenameLoading] = useState(false);
  const [renameSaving, setRenameSaving] = useState(false);
  const [renameError, setRenameError] = useState('');
  const [renameNotice, setRenameNotice] = useState('');
  const renameOpenerRef = useRef<HTMLButtonElement | null>(null);

  async function openRenameDialog() {
    if (!context.token || !canonicalId) return;
    setRenameError('');
    setRenameNotice('');
    setRenameValue(resolvedProvider?.name ?? '');
    setRenameLoading(true);
    setRenameOpen(true);
    try {
      const res = await request<{
        data: { name: string; description: string; website_url: string; logo_url: string; revision: number };
      }>(context.token, `/api/v1/admin/providers/${encodeURIComponent(canonicalId)}`, 'GET');
      setRenameValue(res.data.name ?? '');
      setRenameRevision(res.data.revision);
      setRenameProfileMeta({
        description: res.data.description ?? '',
        website_url: res.data.website_url ?? '',
        logo_url: res.data.logo_url ?? '',
      });
    } catch (cause) {
      setRenameError(
        cause instanceof VendorRequestError
          ? cause.message
          : uiT('Could not load current provider name.', '无法读取当前供应商名称。'),
      );
    } finally {
      setRenameLoading(false);
    }
  }

  async function submitRename(event: FormEvent) {
    event.preventDefault();
    const trimmed = renameValue.trim();
    if (!trimmed || !context.token || !canonicalId) return;
    setRenameSaving(true);
    setRenameError('');
    try {
      await request(
        context.token,
        `/api/v1/admin/providers/${encodeURIComponent(canonicalId)}`,
        'PATCH',
        {
          name: trimmed,
          description: renameProfileMeta.description,
          website_url: renameProfileMeta.website_url,
          logo_url: renameProfileMeta.logo_url,
          expected_revision: renameRevision,
        },
      );
      invalidateForMutation(context.token, '/api/v1/admin/providers', 'PATCH');
      context.reloadProviderDirectory?.();
      window.dispatchEvent(new Event('niu:provider-profile-updated'));
      setRenameOpen(false);
      setRenameNotice(uiT('Display name updated.', '显示名称已更新。'));
    } catch (cause) {
      setRenameError(
        cause instanceof VendorRequestError
          ? cause.message
          : uiT('Could not update display name.', '无法更新显示名称。'),
      );
    } finally {
      setRenameSaving(false);
    }
  }

  if (!(context.session?.kind === 'installation' || context.session?.permissions?.platform_admin)) {
    return (
      <>
        <PageHeader title={uiT('Providers')} />
        <section className="panel provider-access-message">
          <ShieldCheck />
          <h2>{uiT('Provider access required')}</h2>
          <p>{uiT('Providers and agreed rates are controlled by platform administration.')}</p>
        </section>
      </>
    );
  }

  return (
    <div className="space-y-6 pb-6">
      <PageHeader
        title={resolvedProvider?.name || uiT('Providers')}
        action={
          canonicalId ? (
            <Button
              ref={renameOpenerRef}
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void openRenameDialog()}
            >
              <IconPencil size={14} aria-hidden="true" />
              <span>{uiT('Rename', '修改名称')}</span>
            </Button>
          ) : undefined
        }
      />

      {renameNotice && (
        <p role="status" className="text-sm text-foreground">
          {renameNotice}
        </p>
      )}

      {search.get('manage') !== 'keys' && !search.has('action') && !search.has('create') && !search.has('vendor') && canonicalId && context.token ? (
        <ModelCosts key={canonicalId} token={context.token} providerId={canonicalId}
          path={`/admin/providers/${encodeURIComponent(activeSlug)}`}
          catalog={workspaceModelsHref(context.workspace, context.workspaces)}/>
      ) : <>
        <Button asChild variant="link" size="sm"><Link to={`/admin/providers/${encodeURIComponent(activeSlug)}`}>{uiT('Models and costs','模型与成本')}</Link></Button>
      <ConnectGate>
        {({ token, session, refreshWorkspace }) =>
          session ? (
            <ProvidersView
              embedded
              key={`keys:${token}:${canonicalId}`}
              token={token}
              session={session}
              refreshWorkspace={refreshWorkspace}
              catalogPath={workspaceModelsHref(context.workspace, context.workspaces)}
              providerId={canonicalId}
              providerSlug={activeSlug || canonicalId}
              organizationId={context.organization?.id}
            />
          ) : (
            <section className="rounded-[var(--radius-panel)] bg-card p-5">
              <FormSectionSkeleton fields={2} label={uiT('Checking session permissions…')} />
            </section>
          )
        }
      </ConnectGate>

      <ProviderModelPolicySection
        key={`policy:${canonicalId}`}
        providerId={canonicalId}
        providerSlug={activeSlug || canonicalId}
      />
      <details className="space-y-3">
        <summary className="cursor-pointer text-sm font-medium">{uiT('Profile and integration', '供应商资料与集成设置')}</summary>
        <ProviderSettings key={`profile:${canonicalId}`} />
      </details>

      </>}
      {/* Focused single-level Rename Provider Dialog */}
      <Dialog
        open={renameOpen}
        onOpenChange={open => {
          if (!renameSaving && !open) setRenameOpen(false);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (renameOpenerRef.current?.isConnected) {
              event.preventDefault();
              renameOpenerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{uiT('Rename provider', '修改名称')}</DialogTitle>
            <DialogDescription>
              {uiT('Only updates the display name. Model call names remain unchanged.', '仅改变显示名称，调用名称不变。')}
            </DialogDescription>
          </DialogHeader>
          <form onSubmit={event => void submitRename(event)} className="space-y-4">
            <div className="grid gap-2">
              <Label htmlFor="provider-rename-input">{uiT('Display name', '显示名称')}</Label>
              <Input
                id="provider-rename-input"
                required
                maxLength={100}
                autoFocus
                disabled={renameLoading || renameSaving}
                value={renameValue}
                onChange={event => setRenameValue(event.target.value)}
              />
            </div>
            {renameError && (
              <p role="alert" className="text-sm text-destructive">
                {renameError}
              </p>
            )}
            <DialogFooter>
              <Button type="button" variant="outline" disabled={renameSaving} onClick={() => setRenameOpen(false)}>
                {uiT('Cancel')}
              </Button>
              <Button type="submit" disabled={renameLoading || renameSaving || !renameValue.trim()}>
                {renameSaving ? uiT('Saving…') : uiT('Save name', '保存名称')}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
