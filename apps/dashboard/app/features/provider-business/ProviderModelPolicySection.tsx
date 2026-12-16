import { useEffect, useMemo, useRef, useState } from 'react';
import { Link } from 'react-router';
import {
  IconChevronDown,
  IconDownload,
  IconListSearch,
  IconPercentage,
  IconPlus,
  IconRefresh,
  IconShieldOff,
  IconSparkles,
  IconTrash,
} from '@tabler/icons-react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia } from '@/components/ui/empty';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { request } from '@/features/providers/api';
import { formatDiscountBadge, formatPer1MShort } from './upstream-pricing';
import { ProviderPolicyDialogs } from './ProviderPolicyDialogs';
import { useProviderModelPolicy } from './useProviderModelPolicy';

type DiscoveredCandidateRow = {
  vendor_id: string;
  key_alias?: string | null;
  short_label?: string | null;
  key_last4?: string | null;
  model_alias: string;
  upstream_model: string;
  pricing_status: string;
  probe_status: string;
  callable_ready: boolean;
  operator_disabled?: boolean;
  health_isolated?: boolean;
  health_issue?: string | null;
  route_served_by_sibling?: boolean;
  next_check_at?: string | null;
};

export default function ProviderModelPolicySection({
  providerId,
  providerSlug,
}: {
  providerId: string;
  providerSlug: string;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const state = useProviderModelPolicy(providerId);
  const {
    token,
    isZh,
    commercialEnabled,
    canManage,
    platformCurrency,
    profile,
    connections,
    importConnections,
    hasEnabledKey,
    offers,
    offersComplete,
    resolvedRows,
    rowByAlias,
    officialCatalog,
    counts,
    accessMode,
    defaultDiscountBps,
    defaultDiscountPercent,
    allowlistedModels,
    blocklistedModels,
    loading,
    error,
    setError,
    notice,
    busy,
    importing,
    revision,
    setRevision,
    setNotice,
    activeModal,
    setActiveModal,
    browserInitialFilter,
    setBrowserInitialFilter,
    pickerQuery,
    setPickerQuery,
    pickerSelected,
    setPickerSelected,
    discountInput,
    setDiscountInput,
    discountError,
    setDiscountError,
    singleDiscountAlias,
    setSingleDiscountAlias,
    mediaRateModel,
    setMediaRateModel,
    refreshAll,
    applyPolicySync,
    handleModeChange,
    handleDefaultDiscountSubmit,
    handleImportAndSync,
    handlePickerSave,
    handleRemoveFromList,
    handleSingleDiscountSave,
  } = state;

  const browserTriggerRef = useRef<HTMLButtonElement>(null);
  const batchPricingTriggerRef = useRef<HTMLButtonElement>(null);
  const discountTriggerRef = useRef<HTMLButtonElement>(null);
  const pickerTriggerRef = useRef<HTMLButtonElement>(null);
  const [discoveredCandidates, setDiscoveredCandidates] = useState<DiscoveredCandidateRow[]>([]);

  useEffect(() => {
    if (!token || !providerId) return;
    const controller = new AbortController();
    void request<{ discovered_candidates?: DiscoveredCandidateRow[] }>(
      token,
      `/api/v1/admin/providers/${encodeURIComponent(providerId)}/agreements`,
      'GET',
      undefined,
      controller.signal,
    )
      .then(res => {
        if (!controller.signal.aborted) {
          setDiscoveredCandidates(Array.isArray(res?.discovered_candidates) ? res.discovered_candidates : []);
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) setDiscoveredCandidates([]);
      });
    return () => controller.abort();
  }, [token, providerId, revision, connections.length]);

  const unreadyCandidates = useMemo(
    () => discoveredCandidates.filter(item => !item.callable_ready && !item.operator_disabled && !item.health_isolated),
    [discoveredCandidates],
  );

  const modeLabel = {
    all: uiT('All models (default)', '全部模型（默认）'),
    blocklist: uiT('Blocklist (exclude selected)', '黑名单（排除指定模型）'),
    allowlist: uiT('Allowlist (only selected)', '白名单（仅允许指定模型）'),
  }[accessMode];

  const scopedListAliases =
    accessMode === 'blocklist' ? blocklistedModels : accessMode === 'allowlist' ? allowlistedModels : [];

  const pickerCandidates = useMemo(() => {
    const existing = new Set(scopedListAliases);
    const q = pickerQuery.trim().toLowerCase();
    return resolvedRows.filter(row => {
      if (existing.has(row.alias)) return false;
      if (!q) return true;
      return `${row.publicId} ${row.alias} ${row.primary?.model.upstream_model ?? ''}`.toLowerCase().includes(q);
    });
  }, [resolvedRows, scopedListAliases, pickerQuery]);

  const singleDiscountRow = singleDiscountAlias ? rowByAlias.get(singleDiscountAlias) ?? null : null;

  if (!error && !connections.length && !counts.total && !unreadyCandidates.length && !notice) return null;

  const hasModelsToActivate = commercialEnabled && counts.unactivatedPricedCount > 0;
  const hasUnpricedModels = commercialEnabled && hasEnabledKey && counts.unpricedCount > 0;
  return (
    <section
      className="space-y-4"
      aria-label={commercialEnabled ? uiT('Models', '模型') : uiT('Model access', '模型可用范围')}
    >
      <div className="rounded-[var(--radius-panel)] bg-card p-5 space-y-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-[15px] font-semibold">
                {commercialEnabled ? uiT('Models', '模型') : uiT('Model access', '模型可用范围')}
              </h2>
              {!loading && counts.total > 0 && (
                counts.isolated > 0 ? (
                  <Badge variant="destructive" className="font-normal tabular-nums">
                    {counts.active > 0
                      ? uiF('{0} callable · {1} upstream isolated · {2} synced', [counts.active, counts.isolated, counts.total])
                      : uiF('{0} enabled · {1} upstream isolated · {2} synced', [counts.configuredEnabled, counts.isolated, counts.total])}
                  </Badge>
                ) : (
                  <Badge variant={counts.active > 0 ? 'secondary' : 'outline'} className="font-normal tabular-nums">
                    {uiF('{0} active · {1} synced', [counts.active, counts.total])}
                  </Badge>
                )
              )}
            </div>

          </div>

          <div className="flex flex-wrap items-center gap-2">
            {importConnections.length === 1 && (
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={!canManage || loading || busy || importing}
                onClick={() => void handleImportAndSync(importConnections[0])}
              >
                <IconDownload size={15} aria-hidden="true" />
                <span>{importing ? uiT('Importing…') : uiT('Import and apply rules', '导入并应用规则')}</span>
              </Button>
            )}
            {importConnections.length > 1 && (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button type="button" size="sm" variant="outline" disabled={!canManage || loading || busy || importing}>
                    <IconDownload size={15} aria-hidden="true" />
                    <span>{importing ? uiT('Importing…') : uiT('Import and apply rules', '导入并应用规则')}</span>
                    <IconChevronDown size={15} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem disabled={busy} onSelect={() => void handleImportAndSync()}>
                    {uiT('Sync all enabled keys', '同步全部已启用密钥')}
                  </DropdownMenuItem>
                  {importConnections.map(c => (
                    <DropdownMenuItem key={c.id} disabled={busy} onSelect={() => void handleImportAndSync(c)}>
                      {uiF('Import from {0}', [c.name || uiT('Unnamed API key')])}
                    </DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
            <Button
              ref={browserTriggerRef}
              type="button"
              size="sm"
              variant="outline"
              disabled={loading || !connections.length}
              onClick={() => {
                setBrowserInitialFilter('all');
                setActiveModal('browser');
              }}
            >
              <IconListSearch size={15} aria-hidden="true" />
              <span>{counts.total > 0 ? uiF('Browse models ({0})', [counts.total]) : uiT('Browse models', '浏览模型')}</span>
            </Button>
            <Button
              type="button"
              size="icon-sm"
              variant="ghost"
              aria-label={uiT('Refresh models', '刷新模型')}
              title={uiT('Refresh models', '刷新模型')}
              disabled={loading || busy}
              onClick={() => { setError(''); setRevision(v => v + 1); }}
            >
              <IconRefresh size={15} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
            </Button>
          </div>
        </div>

        {notice && <p role="status" className="text-sm text-foreground">{uiT(notice)}</p>}
        {error && (
          <Alert variant="destructive">
            <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
              <span>{uiT(error)}</span>
              <Button type="button" variant="outline" size="sm" onClick={() => { setError(''); setRevision(v => v + 1); }}>
                {uiT('Refresh models', '刷新模型')}
              </Button>
            </AlertDescription>
          </Alert>
        )}

        {loading && !profile ? (
          <FormSectionSkeleton fields={2} label={uiT('Loading models…')} />
        ) : (
          <>
            <details className="space-y-3">
              <summary className="cursor-pointer text-sm font-medium">{commercialEnabled ? uiT('Access rules and purchase discount', '访问规则与采购折扣') : uiT('Model access', '模型可用范围')}</summary>
            <div className={`grid gap-4 ${commercialEnabled ? 'sm:grid-cols-2' : 'sm:max-w-sm'}`}>
              <div className="grid gap-2">
                <Label htmlFor="provider-model-access-mode">{uiT('Model access', '模型可用范围')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      id="provider-model-access-mode"
                      type="button"
                      variant="outline"
                      className="w-full justify-between font-normal"
                      disabled={!canManage || busy || !profile}
                    >
                      <span>{modeLabel}</span>
                      <IconChevronDown size={16} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start" className="w-[var(--radix-dropdown-menu-trigger-width)]">
                    <DropdownMenuRadioGroup value={accessMode} onValueChange={val => void handleModeChange(val)}>
                      <DropdownMenuRadioItem value="all">{uiT('All models (default)', '全部模型（默认）')}</DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="blocklist">{uiT('Blocklist (exclude selected)', '黑名单（排除指定模型）')}</DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="allowlist">{uiT('Allowlist (only selected)', '白名单（仅允许指定模型）')}</DropdownMenuRadioItem>
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>

              {commercialEnabled && (
                <div className="grid gap-2">
                  <span className="text-sm font-medium leading-snug">
                    {uiT('Default purchase discount', '默认采购折扣')}
                  </span>
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-input bg-background px-3 min-h-9 py-1.5 text-sm">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium">{formatDiscountBadge(defaultDiscountPercent, isZh)}</span>
                      {counts.customOverrideCount > 0 && (
                        <span className="text-xs text-muted-foreground">
                          · {counts.customOverrideCount === 1
                            ? uiT('1 custom model override', '1 个模型单独设价')
                            : uiF('{0} custom model overrides', [counts.customOverrideCount])}
                        </span>
                      )}
                    </div>
                    <Button
                      ref={discountTriggerRef}
                      type="button"
                      variant="ghost"
                      size="xs"
                      disabled={!canManage || busy || !profile}
                      onClick={() => {
                        setDiscountInput(String(defaultDiscountPercent));
                        setDiscountError('');
                        setActiveModal('default-discount');
                      }}
                    >
                      <IconPercentage size={14} aria-hidden="true" />
                      <span>{uiT('Edit discount', '修改折扣')}</span>
                    </Button>
                  </div>
                </div>
              )}
            </div>

            </details>

            {counts.isolated > 0 && (
              <div className="border-t border-border/60 pt-4 flex flex-wrap items-center justify-between gap-3 text-sm" data-testid="provider-models-upstream-isolated">
                <span className="text-muted-foreground">
                  {counts.isolated === 1
                    ? uiT(
                        '1 enabled, priced model is temporarily isolated due to upstream refusals or rate limits. No re-enabling or repricing is needed; inspect health and run verification once ready.',
                        '1 个已启用且已定价模型因上游拒绝或限流被暂时隔离。无需重新定价或重复启用，请在上方密钥的「限流与健康」中查看原因并在就绪后复查恢复。',
                      )
                    : uiF(
                        '{0} enabled, priced models are temporarily isolated due to upstream refusals or rate limits. Inspect health on the key above to verify recovery.',
                        [counts.isolated],
                      )}
                </span>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={() => {
                    setBrowserInitialFilter('isolated');
                    setActiveModal('browser');
                  }}
                >
                  {uiT('View isolated models', '查看被隔离模型')}
                </Button>
              </div>
            )}

            {accessMode === 'all' && (!hasEnabledKey || counts.total === 0 || hasModelsToActivate || hasUnpricedModels) && (
              <div className="border-t border-border/60 pt-4 flex flex-wrap items-center justify-between gap-3 text-sm text-muted-foreground">
                {!hasEnabledKey && <span>
                  {connections.some(connection => connection.has_credential)
                    ? uiT('All configured API keys are disabled.', '所有已配置的 API 密钥均已停用。')
                    : uiT('API key not configured', 'API 密钥未配置')}
                </span>}
                {hasEnabledKey && counts.total === 0 && unreadyCandidates.length === 0 && <span>{uiT('No models synced yet.', '尚未同步模型。')}</span>}
                {hasEnabledKey && counts.total === 0 && unreadyCandidates.length > 0 && (
                  <span>
                    {uiF('{0} model(s) discovered and awaiting procurement terms before automated verification can complete.', [unreadyCandidates.length])}
                  </span>
                )}
                {hasEnabledKey && hasUnpricedModels && (
                  <span>
                    {officialCatalog
                      ? uiF('{0} imported models need operator-confirmed prices before customers can call them.', [counts.unpricedCount])
                      : uiF('{0} imported models do not have configured prices yet.', [counts.unpricedCount])}
                  </span>
                )}
                <div className="flex flex-wrap items-center gap-2">
                  {hasUnpricedModels && (
                    <Button
                      ref={batchPricingTriggerRef}
                      type="button"
                      size="sm"
                      disabled={!canManage || busy}
                      onClick={() => setActiveModal('batch-pricing')}
                    >
                      <IconSparkles size={15} aria-hidden="true" />
                      <span>{uiF('Review & publish prices ({0})', [counts.unpricedCount])}</span>
                    </Button>
                  )}
                  {hasEnabledKey && hasModelsToActivate && (
                    <Button
                      type="button"
                      size="sm"
                      variant={hasUnpricedModels ? 'outline' : 'default'}
                      disabled={!canManage || busy}
                      onClick={() => void applyPolicySync('all', defaultDiscountBps, allowlistedModels, blocklistedModels, false)}
                    >
                      {busy
                        ? uiT('Activating…', '正在启用…')
                        : counts.unactivatedPricedCount === 1
                          ? uiT('Activate 1 priced model', '一键启用 1 个已定价模型')
                          : uiF('Activate {0} priced models', [counts.unactivatedPricedCount])}
                    </Button>
                  )}
                </div>
              </div>
            )}

            {unreadyCandidates.length > 0 && (
              <div className="border-t border-border/60 pt-4 space-y-3" data-testid="discovered-model-candidates">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="space-y-0.5">
                    <h3 className="text-sm font-medium">
                      {uiF('Discovered models awaiting pricing or verification ({0})', [unreadyCandidates.length])}
                    </h3>
                    <p className="text-xs text-muted-foreground">
                      {uiT(
                        'Already discovered from your connected API keys (not callable yet). Saving an active procurement agreement automatically resumes verification without manual re-import.',
                        '已从已接入密钥自动发现（暂不可调用）。补齐并确认采购约定后将自动继续实测验证，无需手动重复导入。',
                      )}
                    </p>
                  </div>
                </div>
                <div className="table-wrap">
                  <Table>
                    <TableHeader>
                      <TableRow>
                        <TableHead>{uiT('Model', '模型')}</TableHead>
                        <TableHead className="whitespace-nowrap">{uiT('Key', '密钥')}</TableHead>
                        <TableHead className="whitespace-nowrap">{uiT('Status', '状态')}</TableHead>
                        <TableHead className="text-right whitespace-nowrap">{uiT('Action', '操作')}</TableHead>
                      </TableRow>
                    </TableHeader>
                    <TableBody>
                      {unreadyCandidates.map(cand => {
                        const keyTag = [cand.short_label, cand.key_alias, cand.key_last4 ? `••••${cand.key_last4}` : null]
                          .filter(Boolean)
                          .join(' · ');
                        const statusText =
                          cand.pricing_status === 'missing_agreement'
                            ? uiT('Awaiting procurement terms', '待补充采购约定')
                            : cand.pricing_status === 'awaiting_official_reference'
                              ? uiT('Awaiting official list price', '等待官方报价')
                              : cand.pricing_status === 'channel_advertised'
                                ? uiT('Channel price requires agreement', '渠道价待确认采购约定')
                                : cand.probe_status === 'failed_auth'
                                  ? uiT('Key check failed (auth)', '密钥鉴权未通过')
                                  : uiT('Pending verification', '待实测验证');
                        return (
                          <TableRow key={`${cand.vendor_id}:${cand.model_alias}`}>
                            <TableCell className="font-mono text-xs break-all">
                              {cand.upstream_model || cand.model_alias}
                            </TableCell>
                            <TableCell className="whitespace-nowrap text-xs text-muted-foreground">
                              {keyTag || uiT('Connected key', '已连接密钥')}
                            </TableCell>
                            <TableCell className="whitespace-nowrap">
                              <Badge variant="outline" className="font-normal">{statusText}</Badge>
                            </TableCell>
                            <TableCell className="text-right whitespace-nowrap">
                              <Button asChild size="xs" variant="outline">
                                <Link
                                  to={`/admin/providers/${encodeURIComponent(providerSlug || providerId)}/models?vendor=${encodeURIComponent(cand.vendor_id)}&action=edit-agreement`}
                                >
                                  {uiT('Set procurement terms', '补充采购约定')}
                                </Link>
                              </Button>
                            </TableCell>
                          </TableRow>
                        );
                      })}
                    </TableBody>
                  </Table>
                </div>
              </div>
            )}

            {(accessMode === 'blocklist' || accessMode === 'allowlist') && (
              <div className="border-t border-border/60 pt-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="space-y-0.5">
                    <h3 className="text-sm font-medium">
                      {accessMode === 'blocklist'
                        ? uiF('Blocked models ({0})', [blocklistedModels.length])
                        : uiF('Allowlisted models ({0})', [allowlistedModels.length])}
                    </h3>
                    <p className="text-xs text-muted-foreground">
                      {accessMode === 'blocklist'
                        ? uiT('Models on this list are excluded from sync.', '同步时排除下列模型。')
                        : uiT('Only listed models are eligible for sync.', '同步时只允许下列模型。')}
                    </p>
                  </div>
                  <Button
                    ref={pickerTriggerRef}
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={!canManage || busy || counts.total === 0}
                    onClick={() => {
                      setPickerQuery('');
                      setPickerSelected(new Set());
                      setActiveModal('picker');
                    }}
                  >
                    <IconPlus size={15} aria-hidden="true" />
                    <span>{accessMode === 'blocklist' ? uiT('Add blocked models', '添加排除模型') : uiT('Add allowed models', '添加白名单模型')}</span>
                  </Button>
                </div>

                {scopedListAliases.length === 0 ? (
                  <Empty className="py-6">
                    <EmptyHeader>
                      <EmptyMedia variant="icon">
                        <IconShieldOff size={18} aria-hidden="true" />
                      </EmptyMedia>
                      <EmptyDescription>
                        {accessMode === 'blocklist'
                          ? uiT('No models excluded.', '尚未排除任何模型。')
                          : uiT('Add models to include them in sync.', '白名单为空，请添加允许同步的模型。')}
                      </EmptyDescription>
                    </EmptyHeader>
                  </Empty>
                ) : (
                  <div className="table-wrap">
                    <Table>
                      <TableHeader>
                        <TableRow>
                          <TableHead>{uiT('Model')}</TableHead>
                          {accessMode === 'allowlist' && commercialEnabled && (
                            <TableHead className="whitespace-nowrap">{uiT('Discount & cost', '折扣 / 采购成本')}</TableHead>
                          )}
                          <TableHead className="whitespace-nowrap">{uiT('Status')}</TableHead>
                          <TableHead className="text-right whitespace-nowrap">{uiT('Actions')}</TableHead>
                        </TableRow>
                      </TableHeader>
                      <TableBody>
                        {scopedListAliases.map(alias => {
                          const row = rowByAlias.get(alias);
                          return (
                            <TableRow key={alias}>
                              <TableCell className="font-medium break-all">
                                {row?.primary?.model.upstream_model ?? row?.publicId ?? alias}
                                {row?.primary && row.primary.model.upstream_model !== row.publicId && (
                                  <p className="font-mono text-xs font-normal text-muted-foreground break-all">{row.publicId}</p>
                                )}
                              </TableCell>
                              {accessMode === 'allowlist' && commercialEnabled && (
                                <TableCell className="whitespace-nowrap text-sm">
                                  {row?.offer && row.offer.rate_kind !== 'media' ? (
                                    <span>
                                      {formatDiscountBadge(row.discountPercent, isZh)} ·{' '}
                                      <span className="text-xs text-muted-foreground tabular-nums">
                                        {formatPer1MShort(row.offer.prompt_rate, row.offer.currency)} /{' '}
                                        {formatPer1MShort(row.offer.completion_rate, row.offer.currency)}
                                      </span>
                                    </span>
                                  ) : (
                                    <span className="text-xs text-muted-foreground">{formatDiscountBadge(defaultDiscountPercent, isZh)}</span>
                                  )}
                                </TableCell>
                              )}
                              <TableCell className="whitespace-nowrap">
                                {accessMode === 'blocklist' ? (
                                  <Badge variant="outline" className="font-normal">{uiT('Blocked', '已排除')}</Badge>
                                ) : row?.isActive ? (
                                  <Badge variant="secondary" className="font-normal">{uiT('Enabled', '已启用')}</Badge>
                                ) : (
                                  <Badge variant="outline" className="font-normal">{uiT('Inactive', '未启用')}</Badge>
                                )}
                              </TableCell>
                              <TableCell className="text-right whitespace-nowrap">
                                <div className="inline-flex items-center justify-end gap-1">
                                  {accessMode === 'allowlist' && commercialEnabled && row && (
                                    <Button
                                      type="button"
                                      size="xs"
                                      variant="outline"
                                      disabled={!canManage || busy}
                                      onClick={() => {
                                        setDiscountError('');
                                        setSingleDiscountAlias(alias);
                                        setActiveModal('single-discount');
                                      }}
                                    >
                                      {row.isActive ? uiT('Discount', '折扣') : uiT('Set price & enable', '设价并启用')}
                                    </Button>
                                  )}
                                  <Button
                                    type="button"
                                    size="xs"
                                    variant="ghost"
                                    disabled={!canManage || busy}
                                    aria-label={uiF('Remove {0}', [alias])}
                                    onClick={() => void handleRemoveFromList(alias)}
                                  >
                                    <IconTrash size={14} aria-hidden="true" />
                                    <span>{uiT('Remove', '移除')}</span>
                                  </Button>
                                </div>
                              </TableCell>
                            </TableRow>
                          );
                        })}
                      </TableBody>
                    </Table>
                  </div>
                )}
              </div>
            )}
          </>
        )}
      </div>

      <ProviderPolicyDialogs
        activeModal={activeModal}
        setActiveModal={setActiveModal}
        busy={busy}
        token={token}
        providerId={providerId}
        providerSlug={providerSlug}
        canManage={canManage}
        commercialEnabled={commercialEnabled}
        platformCurrency={platformCurrency}
        offers={offers}
        offersComplete={offersComplete}
        browserInitialFilter={browserInitialFilter}
        browserTriggerRef={browserTriggerRef}
        batchPricingTriggerRef={batchPricingTriggerRef}
        discountTriggerRef={discountTriggerRef}
        pickerTriggerRef={pickerTriggerRef}
        connections={connections}
        resolvedRows={resolvedRows}
        officialCatalog={officialCatalog}
        accessMode={accessMode}
        defaultDiscountPercent={defaultDiscountPercent}
        discountInput={discountInput}
        setDiscountInput={setDiscountInput}
        discountError={discountError}
        setDiscountError={setDiscountError}
        onSubmitDefaultDiscount={handleDefaultDiscountSubmit}
        pickerQuery={pickerQuery}
        setPickerQuery={setPickerQuery}
        pickerCandidates={pickerCandidates}
        pickerSelected={pickerSelected}
        setPickerSelected={setPickerSelected}
        onSavePicker={handlePickerSave}
        singleDiscountRow={singleDiscountRow}
        setSingleDiscountAlias={setSingleDiscountAlias}
        onSaveSingleDiscount={handleSingleDiscountSave}
        mediaRateModel={mediaRateModel}
        setMediaRateModel={setMediaRateModel}
        revision={revision}
        onRefreshAll={refreshAll}
        onBatchPublishedNotice={({ published, creditsPublished }) =>
          setNotice(
            creditsPublished > 0
              ? uiT(`Published ${published} prices and ${creditsPublished} credit rates. Check verification in Models and costs.`,`已发布 ${published} 项报价和 ${creditsPublished} 条额度费率。请在「模型与成本」查看实测结果。`)
              : uiT(`Published prices for ${published} models. Check verification in Models and costs.`,`已为 ${published} 个模型发布报价。请在「模型与成本」查看实测结果。`),
          )
        }
        onMediaSavedNotice={() => setNotice(uiT('Media rate saved.'))}
      />
    </section>
  );
}
