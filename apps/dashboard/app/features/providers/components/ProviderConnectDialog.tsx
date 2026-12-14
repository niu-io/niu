import ProviderMark from './ProviderMark';
import { useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { useLocale } from '@/shell/ui-locale';
import { useDashboardContext } from '@/shell/dashboard-context';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription, DialogFooter } from '@/components/ui/dialog';
import { ProviderRequestError, request, writeMayHaveCommitted, type ProviderConnection, type ProviderIntegration } from '../api';
import type { ProviderPreset } from '../provider-presets';
import { isOfficialManualPricingProvider } from '@/features/provider-business/official-reference-prices';

/** Administrator-managed Provider setup, with saved-key recovery independent of catalog availability. */
export default function ProviderConnectDialog({ preset, onClose, onCloseAutoFocus, onSaved }: { preset: ProviderPreset; onClose: () => void; onCloseAutoFocus?: (event: Event) => void; onSaved: () => void }) {
  const { t, format } = useLocale();
  const { token, organization, refreshWorkspace } = useDashboardContext();
  const isOfficialManual = isOfficialManualPricingProvider(preset.id);
  const [name, setName] = useState(preset.name);
  const [base, setBase] = useState(preset.apiBase);
  const [key, setKey] = useState('');
  const [connection, setConnection] = useState<ProviderConnection | null>(null);
  const [providerPath, setProviderPath] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [uncertain, setUncertain] = useState(false);
  const [imported, setImported] = useState<{ imported: number; discovered: number } | null>(null);
  async function connect(event: FormEvent) {
    event.preventDefault();
    if (busy || imported || !organization || uncertain) return;
    setBusy(true); setError('');
    let saved = connection;
    try {
      if (!saved) {
        try {
          const result = await request<{ data: ProviderConnection }>(token, '/api/v1/admin/providers/connections', 'POST', {
            name: name.trim(), adapter: preset.adapter, api_base: base.trim(), api_key: key,
            enabled: true, create_supplier: true,
          });
          saved = result.data;
          if (!saved?.id) throw new Error('Invalid creation response.');
          setConnection(saved); setKey(''); onSaved();
        } catch (reason) {
          if (writeMayHaveCommitted(reason)) { setUncertain(true); setKey(''); throw new Error(t('Connection creation could not be confirmed. Close this dialog and refresh Providers before trying again.')); }
          if (reason instanceof ProviderRequestError && reason.status === 409) {
            throw new Error(t('A connection with this name already exists. Open Connection settings to choose a different name.', '已存在同名连接，请展开「连接设置」修改连接名称后重试。'));
          }
          throw reason;
        }
      }
      // Save service identity at Provider scope; credentials inherit it.
      const owner = await request<{data:{id:string; slug?:string}}>(token, `/api/v1/admin/providers/connections/${encodeURIComponent(saved.id)}/supplier`);
      setProviderPath(owner.data.slug || owner.data.id);
      const path = `/api/v1/admin/providers/${encodeURIComponent(owner.data.id)}/integration`;
      const current = await request<{ data: ProviderIntegration }>(token, path);
      if (current.data.effective_type !== preset.integration) {
        await request(token, path, 'PUT', { integration_type: preset.integration, expected_revision: current.data.revision });
      }
      const result = await request<{ data: { imported: number; discovered: number } }>(token, `/api/v1/admin/providers/connections/${encodeURIComponent(saved.id)}/import`, 'POST', {});
      setImported(result.data); onSaved();
      await refreshWorkspace();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : t('Could not connect Provider.'));
    } finally { setBusy(false); }
  }
  const nextHref = providerPath
    ? `/admin/providers/${encodeURIComponent(providerPath)}${!imported?.discovered ? '' : isOfficialManual ? '?openPricing=1' : '?autosync=1'}`
    : '/admin/providers';
  return <Dialog open onOpenChange={open => { if (!open && !busy) onClose(); }}><DialogContent onCloseAutoFocus={onCloseAutoFocus} onInteractOutside={event => { if (busy) event.preventDefault(); }} onEscapeKeyDown={event => { if (busy) event.preventDefault(); }}>
    <DialogHeader><DialogTitle className="flex items-center gap-3"><ProviderMark preset={preset} />{format('Connect {0}', [preset.name])}</DialogTitle><DialogDescription>{imported
      ? format('Discovered {0} models · added {1}', [imported.discovered, imported.imported])
      : connection ? t('API key saved.', '密钥已保存。')
      : t('Save the key and import the model list.', '保存密钥并导入模型列表。')}</DialogDescription></DialogHeader>
    <form onSubmit={event => void connect(event)} className="space-y-4">
      {imported === null ? <>
        {!connection && !uncertain && <>
          <div className="space-y-2"><Label htmlFor="preset-key">{t('Provider API key')}</Label><Input id="preset-key" type="password" autoComplete="new-password" required value={key} maxLength={8192} onChange={event => setKey(event.target.value)} disabled={busy}/></div>
          <a href={preset.website} target="_blank" rel="noreferrer" className="text-sm underline">{t('Provider website')}</a>
          <details><summary className="cursor-pointer text-sm">{t('Connection settings')}</summary><div className="mt-3 space-y-3">
            <div className="space-y-2"><Label htmlFor="preset-name">{t('Connection name')}</Label><Input id="preset-name" required maxLength={100} value={name} onChange={event => setName(event.target.value)} disabled={busy}/></div>
            <div className="space-y-2"><Label htmlFor="preset-base">{t('API base URL')}</Label><Input id="preset-base" type="url" required maxLength={2048} value={base} onChange={event => setBase(event.target.value)} disabled={busy}/></div>
          </div></details>
        </>}
        {connection && !busy && <p role="status">{t('Retry without entering the key again.', '可直接重试，无需再次填写密钥。')}</p>}
      </> : <p role="status">{!imported.discovered
        ? t('No models returned. Check the key permissions.', '上游未返回模型，请检查密钥权限。')
        : isOfficialManual
          ? t('Review purchase costs and customer prices before publishing.', '发布前请核对采购价和客户售价。')
          : t('Sync applies access rules and can enable eligible models.', '同步会应用访问规则，并尝试启用符合条件的模型。')}</p>}
      {error && <p role="alert" className="text-sm text-destructive">{t(error)}</p>}
      <DialogFooter><Button type="button" variant="outline" disabled={busy} onClick={onClose}>{connection || uncertain ? t('Close') : t('Cancel')}</Button>
        {imported === null ? <Button type="submit" disabled={busy || uncertain || !organization || (!connection && (!key.trim() || !name.trim() || !base.trim()))}>{busy ? t('Connecting…') : connection ? t('Retry model import') : t('Connect and import models')}</Button> : <Button asChild><Link to={nextHref} onClick={onClose}>{!imported.discovered ? t('Configure Provider', '配置供应商') : isOfficialManual ? t('Review prices', '核对价格') : t('Sync models', '同步模型')}</Link></Button>}
      </DialogFooter>
    </form>
  </DialogContent></Dialog>;
}
