import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { shouldIgnoreRowNavigation } from '@/lib/interactive-row';
import { isQueryFresh, isQueryInvalidated, peekQuery, primeQuery } from '@/lib/query-cache';
import { useSearchParams } from 'react-router';
import {
  IconBan,
  IconCheck,
  IconChevronDown,
  IconFileDescription,
  IconPlus,
  IconRefresh,
  IconSparkles,
} from '@tabler/icons-react';
import type {
  ParsedProcurementExpression,
  ProcurementAgreementRecord,
  StructuredProcurementTerm,
} from '@niu-io/sdk/admin';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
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
import { Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { TableSkeleton } from '@/components/PageSkeletons';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Textarea } from '@/components/ui/textarea';
import { request, VendorRequestError, type ProviderConnection } from '@/features/providers/api';
import { authenticatedFetch } from '@/lib/authenticated-fetch';
import {
  COMMON_IANA_TIMEZONES,
  detectBrowserIanaTimeZone,
  isValidIanaTimeZone,
  localBoundaryToUtcIso,
  todayDateInTimeZone,
  utcIsoToLocalBoundary,
  type LocalBoundaryParseError,
} from '@/lib/iana-timezone';
import { money } from '@/lib/money';
import { formatUserFacingError } from '@/lib/user-facing-error';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { readLocale, useLocale } from '@/shell/ui-locale';

type ScopeKind = 'account' | 'credential' | 'model';
type BasisKind = 'official_list' | 'channel_advertised' | 'custom_net';
type EntryMode = 'discount' | 'rates' | 'text';

function parsePerMillionNanos(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d{1,10}(\.\d{1,9})?$/.test(trimmed)) return null;
  const [whole, frac = ''] = trimmed.split('.');
  const nanos = BigInt(whole) * 1_000_000_000n + BigInt(frac.padEnd(9, '0'));
  if (nanos > BigInt(Number.MAX_SAFE_INTEGER)) return null;
  return Number(nanos);
}

type ConflictPayload = {
  error?: { code?: string; message?: string };
  active_agreement?: ProcurementAgreementRecord;
  resumed_verification_jobs?: Array<{ job_id: string; vendor_id: string; status: string }>;
};

type DiscoveredCandidate = {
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
};

type ExtendedParsedProcurementExpression = ParsedProcurementExpression & {
  detected_currency?: string | null;
  suggested_basis_kind?: BasisKind | null;
};

function localizeParseGap(gap: string, t: (en: string, zh?: string) => string): string {
  if (gap.startsWith('gap:unsupported_clause:') || gap.startsWith('gap:no_recognized_terms:')) {
    const clause = gap.split(':').slice(2).join(':').trim();
    return clause
      ? t(
          `Could not recognize "${clause}". Enter explicit per-1M token rates with currency, a discount off list price, or switch to Per-1M rates.`,
          `未能识别条款「${clause}」。请填写带计量与币种的明确单价、原厂价折扣，或切换到「固定单价」录入。`,
        )
      : t(
          'Could not identify a deterministic rate or discount. Enter explicit rates with currency or a discount off list price.',
          '未能识别出可执行的费率或折扣。请填写带计量与币种的明确单价或原厂价折扣。',
        );
  }
  if (gap.startsWith('gap:mixed_currencies:')) {
    const list = gap.slice('gap:mixed_currencies:'.length);
    return t(
      `Multiple currencies (${list}) appear in one agreement. Use a single currency per agreement.`,
      `同一采购约定中混用了多个币种（${list}），请统一为单一币种。`,
    );
  }
  if (gap.startsWith('gap:conflicting_direct_rate:')) {
    const dim = gap.slice('gap:conflicting_direct_rate:'.length);
    const label = humanDimension(dim, t);
    return t(
      `Conflicting unit prices were specified for ${label}. Keep only one rate for each usage type.`,
      `同一计费项（${label}）存在多个冲突单价，请只保留一个明确单价。`,
    );
  }
  if (gap.startsWith('gap:missing_unit') || gap.startsWith('gap:missing_currency')) {
    return t(
      'Please specify the unit (for example per 1M tokens) and currency (for example USD or CNY) for the price.',
      '请补充单价的计量单位（如每百万 tokens）与币种（如美元 / USD 或人民币 / CNY）。',
    );
  }
  switch (gap) {
    case 'gap:missing_unit_or_currency':
      return t(
        'Please specify the unit (for example per 1M tokens) and currency (for example USD or CNY) for the price.',
        '请补充单价的计量单位（如每百万 tokens）与币种（如美元 / USD 或人民币 / CNY）。',
      );
    case 'gap:missing_output_rate':
      return t(
        'Output token rate is missing. Specify both input and output rates (or state "output free").',
        '缺少输出价格。请同时写明输入与输出单价（或注明“输出免费”）。',
      );
    case 'gap:missing_input_rate':
      return t(
        'Input token rate is missing. Specify both input and output rates (or state "input free").',
        '缺少输入价格。请同时写明输入与输出单价（或注明“输入免费”）。',
      );
    case 'gap:missing_exact_numeric_terms':
      return t(
        'Vague wording such as "around" or "negotiable" cannot be applied automatically. Enter an exact rate or discount.',
        '“大约 / 待定 / 另议”等模糊表述无法自动计费，请填写确切单价或折扣。',
      );
    case 'gap:unsupported_or_unrecognized_clause':
      return t(
        'Could not identify a deterministic rate or discount. Enter explicit rates, a discount off list price, or switch to Per-1M rates.',
        '未能识别出可执行的费率或折扣。可填写明确单价、原厂价折扣，或切换到「固定单价」录入。',
      );
    case 'gap:conflicting_discount_and_markup':
      return t(
        'Conflicting discount and markup terms were detected in the same clause. Clarify which rule applies.',
        '同一条款中同时出现了下浮与上浮，请明确实际适用的规则。',
      );
    default:
      if (gap.startsWith('Unsupported or unspecified pricing clause')) {
        return t(
          'Could not identify a deterministic rate or discount. Enter explicit per-1M rates with currency or a discount off list price.',
          '未能识别出可执行的费率或折扣。请填写带计量与币种的明确单价或原厂公开价折扣。',
        );
      }
      return t(
        'One or more clauses need clearer pricing terms before saving as active.',
        '部分条款仍不够明确，暂不能直接生效，请补充或存为草稿。',
      );
  }
}

type PreservedBoundary = {
  local: string;
  utc: string;
  timezone: string;
};

function boundaryErrorCopy(
  err: LocalBoundaryParseError,
  fieldLabel: string,
  t: (en: string, zh?: string) => string,
  format: (en: string, args: Array<string | number>) => string,
): string {
  switch (err) {
    case 'invalid_timezone':
      return t(
        'Enter a valid IANA timezone (for example UTC or Asia/Shanghai).',
        '请输入有效的 IANA 业务时区（例如 UTC 或 Asia/Shanghai）。',
      );
    case 'invalid_format':
      return format('{0} must use YYYY-MM-DD (or YYYY-MM-DD HH:MM:SS).', [fieldLabel]);
    case 'invalid_calendar_date':
      return format('{0} is not a valid calendar date.', [fieldLabel]);
    case 'invalid_time':
      return format('{0} contains an invalid time of day.', [fieldLabel]);
    case 'nonexistent_local_time':
      return format('{0} does not exist in the selected timezone (daylight saving transition).', [fieldLabel]);
  }
}

const SUPPORTED_AGREEMENT_CURRENCIES: ReadonlyArray<{ code: string; labelEn: string; labelZh: string }> = [
  { code: 'USD', labelEn: 'USD ($)', labelZh: '美元 (USD)' },
  { code: 'CNY', labelEn: 'CNY (¥)', labelZh: '人民币 (CNY)' },
  { code: 'EUR', labelEn: 'EUR (€)', labelZh: '欧元 (EUR)' },
];

function formatMultiplier(
  num: number | null | undefined,
  den: number | null | undefined,
  t: (en: string, zh?: string) => string,
  isZh: boolean,
): string {
  if (num == null || den == null || den <= 0) return '';
  const pct = (num * 100) / den;
  if (pct === 100) return t('List price (100%)', '原价 (100%)');
  if (pct === 0) return t('Free (0%)', '免费 (0%)');
  const cleanPct = Number.isInteger(pct) ? String(pct) : pct.toFixed(2).replace(/0+$/, '').replace(/\.$/, '');
  if (isZh && pct > 0 && pct < 100) {
    const zhe = pct / 10;
    const cleanZhe = Number.isInteger(zhe) ? String(zhe) : zhe.toFixed(2).replace(/0+$/, '').replace(/\.$/, '');
    return `${cleanZhe} 折 (${cleanPct}%)`;
  }
  return `${cleanPct}%`;
}

function humanDimension(dim: string | null | undefined, t: (en: string, zh?: string) => string): string {
  switch (dim) {
    case 'input_tokens':
      return t('Text input', '文本输入');
    case 'output_tokens':
      return t('Output', '输出');
    case 'cached_input_tokens':
      return t('Cached input', '缓存读取');
    case 'image_input_tokens':
      return t('Image input', '图片输入');
    case 'audio_input_tokens':
      return t('Audio input', '音频输入');
    default:
      return t('All metered tokens', '全部计费项');
  }
}

function summarizeTerm(
  term: StructuredProcurementTerm,
  currency: string,
  t: (en: string, zh?: string) => string,
  format: (en: string, args: Array<string | number>) => string,
  isZh: boolean,
): string {
  const mult = formatMultiplier(term.multiplier_num, term.multiplier_den, t, isZh);
  const dim = term.applies_to_dimension ? humanDimension(term.applies_to_dimension, t) : null;
  switch (term.term_kind) {
    case 'multiplier':
      return dim ? `${dim}: ${mult}` : `${t('Global rate multiplier', '全局折扣')}: ${mult}`;
    case 'dimension_override':
      return `${dim ?? t('Selected dimension', '指定维度')}: ${mult}`;
    case 'tiered_cap': {
      const cap = term.cap_tokens != null ? term.cap_tokens.toLocaleString(readLocale()) : '';
      return format('First {0} tokens at {1}', [cap, mult || t('agreed rate', '约定费率')]);
    }
    case 'monthly_minimum': {
      const amt = term.minimum_spend_nanos != null ? money(String(term.minimum_spend_nanos), currency) : '';
      return format('Account monthly minimum {0}', [amt]);
    }
    case 'quarterly_rebate': {
      const pct =
        term.multiplier_num != null && term.multiplier_den != null && term.multiplier_den > 0
          ? `${((term.multiplier_num * 100) / term.multiplier_den).toFixed(2).replace(/\.?0+$/, '')}%`
          : '';
      return format('Quarterly rebate {0} (tracked separately)', [pct]);
    }
    case 'surcharge_threshold': {
      const th = term.threshold_nanos != null ? money(String(term.threshold_nanos), currency) : '';
      const ex = term.extra_amount_nanos != null ? money(String(term.extra_amount_nanos), currency) : '';
      return format('Above {0}, add {1}', [th, ex]);
    }
    case 'fixed_fee': {
      const rateUnit =
        term.metadata && typeof term.metadata.rate_unit === 'string'
          ? term.metadata.rate_unit
          : null;
      if (rateUnit === 'per_1m_tokens' && term.extra_amount_nanos != null) {
        const amt = term.extra_amount_nanos === 0
          ? t('Free ($0)', '免费 (0)')
          : format('{0} / 1M tokens', [money(String(term.extra_amount_nanos), currency)]);
        return `${dim ?? t('Token rate', '单价')}: ${amt}`;
      }
      if (term.extra_amount_nanos != null) {
        return `${dim ?? t('Fixed fee', '固定费用')}: ${money(String(term.extra_amount_nanos), currency)}`;
      }
      return t('Fixed rate term', '固定费率条款');
    }
    case 'free_allowance':
      return dim
        ? `${dim}: ${t('Free (0 upstream charge)', '免费（无上游费用）')}`
        : t('Free upstream usage (0 charge)', '免上游费用（0 计费）');
    default: {
      const sourceClause =
        term.metadata && typeof term.metadata.source_clause === 'string'
          ? term.metadata.source_clause
          : '';
      return sourceClause || mult || t('Custom term', '自定义条款');
    }
  }
}

function statusBadge(
  status: string,
  t: (en: string, zh?: string) => string,
): { label: string; variant: 'default' | 'secondary' | 'outline' | 'destructive' } {
  switch (status) {
    case 'active':
      return { label: t('Active', '生效中'), variant: 'secondary' };
    case 'scheduled':
      return { label: t('Scheduled', '待生效'), variant: 'secondary' };
    case 'draft':
      return { label: t('Draft', '草稿'), variant: 'outline' };
    case 'cancelled':
      return { label: t('Cancelled', '已取消'), variant: 'destructive' };
    case 'superseded':
      return { label: t('Historical', '历史版本'), variant: 'outline' };
    default:
      return { label: t('Recorded', '已记录'), variant: 'outline' };
  }
}

function basisLabel(basis: string, t: (en: string, zh?: string) => string): string {
  switch (basis) {
    case 'official_list':
      return t('Official list price', '原厂公开价');
    case 'channel_advertised':
      return t('Channel published price', '渠道公开价');
    case 'custom_net':
      return t('Custom net contract', '净价合同');
    default:
      return t('Contract basis', '合同基准');
  }
}

function formatConnectionTag(conn: ProviderConnection): string {
  return [
    conn.identity?.short_label && !conn.name.endsWith(conn.identity.short_label) ? conn.identity.short_label : null,
    conn.name,
    conn.identity?.key_last4 ? `••••${conn.identity.key_last4}` : null,
  ]
    .filter(Boolean)
    .join(' · ');
}

function scopeLabel(
  row: ProcurementAgreementRecord,
  connections: ProviderConnection[],
  connectionsById: Map<string, ProviderConnection>,
  t: (en: string, zh?: string) => string,
  format: (en: string, args: Array<string | number>) => string,
): string {
  const conn = row.vendor_id ? connectionsById.get(row.vendor_id) : undefined;
  const connTag = conn ? formatConnectionTag(conn) : null;
  const matchedAccountConns = row.account_scope_key
    ? connections.filter(c => c.identity?.account_scope_key === row.account_scope_key)
    : [];
  const accountTag =
    matchedAccountConns.length > 0
      ? format('Account-wide ({0})', [matchedAccountConns.map(formatConnectionTag).join(', ')])
      : t('Verified procurement account', '已核验采购账户');

  if (row.scope_kind === 'model' && row.model_aliases.length > 0) {
    const ownerTag = connTag ?? (row.account_scope_key ? accountTag : null);
    return ownerTag ? `${ownerTag} (${row.model_aliases.join(', ')})` : row.model_aliases.join(', ');
  }
  if (row.scope_kind === 'account') {
    return accountTag;
  }
  if (connTag) return connTag;
  if (row.account_scope_key) return accountTag;
  return t('Provider account scope', '供应商账户范围');
}

function formatDateWindow(
  fromIso: string,
  untilIso: string | null,
  tz: string,
  format: (en: string, args: Array<string | number>) => string,
): string {
  const safeTz = tz?.trim() || 'UTC';
  const startLocal = utcIsoToLocalBoundary(fromIso, safeTz);
  if (!startLocal.ok) {
    return untilIso
      ? format('{0} to {1} (exclusive) · UTC', [fromIso, untilIso])
      : format('{0} · Ongoing · UTC', [fromIso]);
  }
  if (!untilIso) {
    return format('{0} · Ongoing · {1}', [startLocal.display, safeTz]);
  }
  const endLocal = utcIsoToLocalBoundary(untilIso, safeTz);
  if (!endLocal.ok) {
    return format('{0} to {1} (exclusive) · UTC', [fromIso, untilIso]);
  }
  return format('{0} to {1} (exclusive) · {2}', [startLocal.display, endLocal.display, safeTz]);
}

export default function ProviderProcurementAgreements({
  token,
  providerId,
  refreshSignal,
  onChanged,
}: {
  token: string;
  providerId: string;
  refreshSignal?: number;
  onChanged?: () => void;
}) {
  const { t, format, isZh } = useLocale();
  const tRef = useRef(t);
  tRef.current = t;
  const { currency: platformCurrency } = usePlatformCurrency();
  const [search] = useSearchParams();
  const requestedKey = search.get('key');

  const connectionsCacheKey = `/api/v1/admin/providers/connections?supplier=${encodeURIComponent(providerId)}`;
  const [connections, setConnections] = useState<ProviderConnection[]>(
    () => (token && providerId ? peekQuery<{ data: ProviderConnection[] }>(token, connectionsCacheKey)?.data ?? [] : []),
  );
  const urlVendorId = requestedKey ? connections.find(c=>c.identity?.short_label===requestedKey)?.id ?? '' : search.get('vendor') ?? '';
  const [selectedVendorId, setSelectedVendorId] = useState<string>(urlVendorId);
  const [includeInactive, setIncludeInactive] = useState(false);
  const initialAgreementsPath = `/api/v1/admin/providers/${encodeURIComponent(providerId)}/agreements${urlVendorId ? `?vendor_id=${encodeURIComponent(urlVendorId)}` : ''}`;
  const initialAgreementsCache = token && providerId
    ? peekQuery<{ data: ProcurementAgreementRecord[]; discovered_candidates?: DiscoveredCandidate[] }>(token, initialAgreementsPath)
    : undefined;
  const [agreements, setAgreements] = useState<ProcurementAgreementRecord[]>(
    () => (Array.isArray(initialAgreementsCache?.data) ? initialAgreementsCache.data : []),
  );
  const [discoveredCandidates, setDiscoveredCandidates] = useState<DiscoveredCandidate[]>(
    () => (Array.isArray(initialAgreementsCache?.discovered_candidates) ? initialAgreementsCache.discovered_candidates : []),
  );
  const [loading, setLoading] = useState(() => !initialAgreementsCache);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const connectionsRequestRef = useRef<AbortController | null>(null);
  const agreementsRequestRef = useRef<AbortController | null>(null);
  const lastRefreshSignalRef = useRef(refreshSignal);

  // Edit / Create agreement single-level dialog state
  const [editorOpen, setEditorOpen] = useState(false);
  const [entryMode, setEntryMode] = useState<EntryMode>('discount');
  const [discountPercent, setDiscountPercent] = useState('90');
  const [expression, setExpression] = useState('');
  const [scopeKind, setScopeKind] = useState<ScopeKind>('credential');
  const [editorVendorId, setEditorVendorId] = useState<string>('');
  const [editorAccountScopeKey, setEditorAccountScopeKey] = useState<string | null>(null);
  const [modelAliasesText, setModelAliasesText] = useState('');
  const [basisKind, setBasisKind] = useState<BasisKind>('official_list');
  const [currency, setCurrency] = useState(platformCurrency || 'USD');
  const [timezone, setTimezone] = useState(() => detectBrowserIanaTimeZone());
  const [effectiveFrom, setEffectiveFrom] = useState(() => todayDateInTimeZone(detectBrowserIanaTimeZone()));
  const [effectiveUntil, setEffectiveUntil] = useState('');
  const preservedStartRef = useRef<PreservedBoundary | null>(null);
  const preservedEndRef = useRef<PreservedBoundary | null>(null);

  // Parse preview state
  const [parsing, setParsing] = useState(false);
  const [parsed, setParsed] = useState<ExtendedParsedProcurementExpression | null>(null);
  const [parsedSignature, setParsedSignature] = useState('');
  const [parseError, setParseError] = useState('');
  const [quickInputRate, setQuickInputRate] = useState('');
  const [quickOutputRate, setQuickOutputRate] = useState('');
  const [quickCachedRate, setQuickCachedRate] = useState('');

  // Save & conflict state
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState('');
  const [conflictActive, setConflictActive] = useState<ProcurementAgreementRecord | null>(null);
  const [expectedRevision, setExpectedRevision] = useState<number | null>(null);
  const idempotencyKeyRef = useRef<string>(crypto.randomUUID());

  // Cancel confirmation single-level dialog state
  const [cancelTarget, setCancelTarget] = useState<ProcurementAgreementRecord | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [cancelError, setCancelError] = useState('');

  const openerRef = useRef<HTMLElement | null>(null);

  const connectionsById = useMemo(() => {
    const map = new Map<string, ProviderConnection>();
    for (const c of connections) map.set(c.id, c);
    return map;
  }, [connections]);

  useEffect(() => {
    if (urlVendorId) setSelectedVendorId(urlVendorId);
  }, [urlVendorId]);

  // Load credentials belonging to this provider using the canonical supplier-scoped endpoint
  const loadConnections = useCallback(async (force = false) => {
    if (!token || !providerId) return;
    const cached = peekQuery<{ data: ProviderConnection[] }>(token, connectionsCacheKey);
    if (cached && !force && !isQueryInvalidated(token, connectionsCacheKey) && isQueryFresh(token, connectionsCacheKey, 20_000)) {
      if (Array.isArray(cached.data)) setConnections(cached.data);
      return;
    }
    connectionsRequestRef.current?.abort();
    const controller = new AbortController();
    connectionsRequestRef.current = controller;
    try {
      const res = await request<{ data: ProviderConnection[] }>(
        token,
        connectionsCacheKey,
        'GET',
        undefined,
        controller.signal,
      );
      if (!controller.signal.aborted && Array.isArray(res?.data)) {
        setConnections(res.data);
        primeQuery(token, connectionsCacheKey, res);
      }
    } catch {
      if (!controller.signal.aborted && !cached) setConnections([]);
    }
  }, [token, providerId, connectionsCacheKey]);

  useEffect(() => {
    void loadConnections();
    return () => connectionsRequestRef.current?.abort();
  }, [loadConnections]);

  const loadAgreements = useCallback(async (force = false) => {
    if (!token || !providerId) return;
    const params = new URLSearchParams();
    if (selectedVendorId) params.set('vendor_id', selectedVendorId);
    if (includeInactive) params.set('include_inactive', 'true');
    const qs = params.size ? `?${params.toString()}` : '';
    const agreementsPath = `/api/v1/admin/providers/${encodeURIComponent(providerId)}/agreements${qs}`;
    const cached = peekQuery<{
      data: ProcurementAgreementRecord[];
      discovered_candidates?: DiscoveredCandidate[];
    }>(token, agreementsPath);
    if (cached && !force && !isQueryInvalidated(token, agreementsPath) && isQueryFresh(token, agreementsPath, 20_000)) {
      setAgreements(Array.isArray(cached.data) ? cached.data : []);
      setDiscoveredCandidates(Array.isArray(cached.discovered_candidates) ? cached.discovered_candidates : []);
      setLoading(false);
      return;
    }
    agreementsRequestRef.current?.abort();
    const controller = new AbortController();
    agreementsRequestRef.current = controller;
    if (cached) {
      setAgreements(Array.isArray(cached.data) ? cached.data : []);
      setDiscoveredCandidates(Array.isArray(cached.discovered_candidates) ? cached.discovered_candidates : []);
      setLoading(false);
    } else {
      setLoading(true);
    }
    setError('');
    try {
      const res = await request<{
        data: ProcurementAgreementRecord[];
        discovered_candidates?: DiscoveredCandidate[];
      }>(
        token,
        agreementsPath,
        'GET',
        undefined,
        controller.signal,
      );
      if (!controller.signal.aborted) {
        setAgreements(Array.isArray(res?.data) ? res.data : []);
        setDiscoveredCandidates(
          Array.isArray(res?.discovered_candidates) ? res.discovered_candidates : [],
        );
        primeQuery(token, agreementsPath, res);
      }
    } catch (cause) {
      if (!controller.signal.aborted) {
        setError(
          cause instanceof VendorRequestError
            ? cause.message
            : tRef.current('Could not load procurement agreements.', '无法读取采购约定。'),
        );
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }, [token, providerId, selectedVendorId, includeInactive]);

  useEffect(() => {
    void loadAgreements();
    return () => agreementsRequestRef.current?.abort();
  }, [loadAgreements]);

  useEffect(() => {
    if (lastRefreshSignalRef.current === refreshSignal) return;
    lastRefreshSignalRef.current = refreshSignal;
    void loadConnections(true);
    void loadAgreements(true);
  }, [refreshSignal, loadConnections, loadAgreements]);

  const openEditor = useCallback(
    (target: ProcurementAgreementRecord | null, presetVendor?: string) => {
      const chosenVendor =
        target?.vendor_id ??
        presetVendor ??
        (target?.account_scope_key
          ? connections.find(c => c.identity?.account_scope_key === target.account_scope_key)?.id ?? ''
          : selectedVendorId || connections[0]?.id || '');
      const chosenConn = chosenVendor ? connectionsById.get(chosenVendor) : undefined;
      // Opening a new agreement must not inherit another model or key's contract.
      const inheritedRef = target;
      const resolvedAccountKey =
        target?.account_scope_key ??
        chosenConn?.identity?.account_scope_key ??
        inheritedRef?.account_scope_key ??
        null;
      const defaultTz =
        inheritedRef?.timezone && isValidIanaTimeZone(inheritedRef.timezone)
          ? inheritedRef.timezone
          : detectBrowserIanaTimeZone();

      const inheritedScope: ScopeKind = target ? (target.scope_kind as ScopeKind) : 'credential';

      setEditorVendorId(chosenVendor);
      setEditorAccountScopeKey(resolvedAccountKey);
      setScopeKind(inheritedScope);
      setModelAliasesText(target?.model_aliases?.join(', ') ?? '');
      setBasisKind((inheritedRef?.basis_kind as BasisKind) || 'official_list');
      setCurrency(inheritedRef?.currency || platformCurrency || 'USD');
      setTimezone(defaultTz);

      if (target) {
        const startLocal = utcIsoToLocalBoundary(target.effective_from, defaultTz);
        const startText = startLocal.ok ? startLocal.display : target.effective_from;
        preservedStartRef.current = {
          local: startText,
          utc: target.effective_from,
          timezone: defaultTz,
        };
        setEffectiveFrom(startText);

        if (target.effective_until) {
          const endLocal = utcIsoToLocalBoundary(target.effective_until, defaultTz);
          const endText = endLocal.ok ? endLocal.display : target.effective_until;
          preservedEndRef.current = {
            local: endText,
            utc: target.effective_until,
            timezone: defaultTz,
          };
          setEffectiveUntil(endText);
        } else {
          preservedEndRef.current = null;
          setEffectiveUntil('');
        }
      } else {
        preservedStartRef.current = null;
        preservedEndRef.current = null;
        setEffectiveFrom(todayDateInTimeZone(defaultTz));
        setEffectiveUntil('');
      }

      setExpression(target?.raw_expression ?? '');
      const existingTerms = Array.isArray(target?.terms_json) ? (target.terms_json as StructuredProcurementTerm[]) : [];
      const singleMult = existingTerms.length === 1 && existingTerms[0].term_kind === 'multiplier' && !existingTerms[0].applies_to_dimension && existingTerms[0].multiplier_num != null && existingTerms[0].multiplier_den === 10_000;
      const onlyFixedRates = existingTerms.length > 0 && existingTerms.every(term => term.term_kind === 'fixed_fee' && term.extra_amount_nanos != null && ['input_tokens', 'output_tokens', 'cached_input_tokens'].includes(term.applies_to_dimension ?? ''));
      if (!target) {
        setEntryMode('discount');
        setDiscountPercent('');
        setQuickInputRate('');
        setQuickOutputRate('');
        setQuickCachedRate('');
      } else if (singleMult) {
        setEntryMode('discount');
        setDiscountPercent(String((existingTerms[0].multiplier_num ?? 10_000) / 100));
        setQuickInputRate('');
        setQuickOutputRate('');
        setQuickCachedRate('');
      } else if (onlyFixedRates) {
        const formatRate = (dim: string) => {
          const found = existingTerms.find(term => term.applies_to_dimension === dim);
          if (!found || found.extra_amount_nanos == null) return '';
          const n = BigInt(found.extra_amount_nanos);
          const frac = (n % 1_000_000_000n).toString().padStart(9, '0').replace(/0+$/, '');
          return frac ? `${n / 1_000_000_000n}.${frac}` : String(n / 1_000_000_000n);
        };
        setEntryMode('rates');
        setDiscountPercent('100');
        setQuickInputRate(formatRate('input_tokens'));
        setQuickOutputRate(formatRate('output_tokens'));
        setQuickCachedRate(formatRate('cached_input_tokens'));
      } else {
        setEntryMode('text');
        setDiscountPercent('90');
        setQuickInputRate('');
        setQuickOutputRate('');
        setQuickCachedRate('');
      }
      setExpectedRevision(target ? target.revision : null);
      setParsed(null);
      setParsedSignature('');
      setParseError('');
      setSaveError('');
      setConflictActive(null);
      idempotencyKeyRef.current = crypto.randomUUID();
      setEditorOpen(true);
    },
    [connections, connectionsById, platformCurrency, selectedVendorId],
  );

  // Strict business-timezone boundary resolution (never silently corrects invalid dates/times/zones).
  const windowResolution = useMemo(() => {
    const tz = timezone.trim();
    if (!isValidIanaTimeZone(tz)) {
      return {
        ok: false as const,
        error: t(
          'Enter a valid IANA timezone (for example UTC or Asia/Shanghai).',
          '请输入有效的 IANA 业务时区（例如 UTC 或 Asia/Shanghai）。',
        ),
      };
    }

    const startTrimmed = effectiveFrom.trim();
    if (!startTrimmed) {
      return {
        ok: false as const,
        error: t('Effective start date is required.', '请填写生效开始日期。'),
      };
    }
    let startUtc: string;
    let startNormalized: string;
    const preservedStart = preservedStartRef.current;
    if (preservedStart && preservedStart.timezone === tz && preservedStart.local === startTrimmed) {
      startUtc = preservedStart.utc;
      startNormalized = preservedStart.local;
    } else {
      const converted = localBoundaryToUtcIso(startTrimmed, tz);
      if (!converted.ok) {
        return {
          ok: false as const,
          error: boundaryErrorCopy(converted.error, t('Effective from', '生效开始时间'), t, format),
        };
      }
      startUtc = converted.utcIso;
      startNormalized = converted.normalizedLocal;
    }

    const endTrimmed = effectiveUntil.trim();
    let endUtc: string | null = null;
    let endNormalized: string | null = null;
    if (endTrimmed) {
      const preservedEnd = preservedEndRef.current;
      if (preservedEnd && preservedEnd.timezone === tz && preservedEnd.local === endTrimmed) {
        endUtc = preservedEnd.utc;
        endNormalized = preservedEnd.local;
      } else {
        const converted = localBoundaryToUtcIso(endTrimmed, tz);
        if (!converted.ok) {
          return {
            ok: false as const,
            error: boundaryErrorCopy(converted.error, t('Effective until', '结束时间'), t, format),
          };
        }
        endUtc = converted.utcIso;
        endNormalized = converted.normalizedLocal;
      }
      if (Date.parse(endUtc) <= Date.parse(startUtc)) {
        return {
          ok: false as const,
          error: t(
            'Effective end must be strictly later than start (end boundary is exclusive).',
            '结束时间必须晚于开始时间（结束边界为不含）。',
          ),
        };
      }
    }

    return {
      ok: true as const,
      timezone: tz,
      startUtc,
      endUtc,
      startNormalized,
      endNormalized,
    };
  }, [effectiveFrom, effectiveUntil, timezone, t, format]);

  const activeEditorAccountScopeKey = useMemo(() => {
    const chosenConn = editorVendorId ? connectionsById.get(editorVendorId) : undefined;
    return chosenConn?.identity?.account_scope_key ?? editorAccountScopeKey ?? null;
  }, [editorVendorId, connectionsById, editorAccountScopeKey]);

  const currentSignature = JSON.stringify([
    expression.trim(),
    windowResolution.ok ? windowResolution.timezone : timezone.trim(),
    windowResolution.ok ? windowResolution.startUtc : effectiveFrom.trim(),
    windowResolution.ok ? windowResolution.endUtc : effectiveUntil.trim(),
  ]);
  const parseIsFresh = Boolean(parsed && parsedSignature === currentSignature);

  async function runParsePreview() {
    if (!windowResolution.ok) {
      setParseError(windowResolution.error);
      return;
    }
    if (!expression.trim()) {
      setParseError(t('Enter your procurement terms expression before parsing.', '请先输入采购约定原文。'));
      return;
    }
    setParsing(true);
    setParseError('');
    setSaveError('');
    try {
      const res = await request<{ data: ExtendedParsedProcurementExpression }>(
        token,
        '/api/v1/admin/providers/agreements/parse',
        'POST',
        {
          expression: expression.trim(),
          effective_from: windowResolution.startUtc,
          effective_until: windowResolution.endUtc,
        },
      );
      setParsed(res.data);
      setParsedSignature(currentSignature);
      const tree = (res.data.computation_tree ?? {}) as Record<string, unknown>;
      const suggestedBasis = (res.data.suggested_basis_kind ?? tree.suggested_basis_kind) as BasisKind | undefined;
      const detectedCurrency = (res.data.detected_currency ?? tree.detected_currency) as string | undefined;
      if (suggestedBasis === 'official_list' || suggestedBasis === 'channel_advertised' || suggestedBasis === 'custom_net') {
        setBasisKind(suggestedBasis);
      }
      if (detectedCurrency && SUPPORTED_AGREEMENT_CURRENCIES.some(c => c.code === detectedCurrency)) {
        setCurrency(detectedCurrency);
      }
    } catch (cause) {
      setParseError(
        cause instanceof VendorRequestError
          ? cause.message
          : t('Could not parse procurement terms.', '无法解析采购约定。'),
      );
    } finally {
      setParsing(false);
    }
  }

  const discountBps = /^\d{1,3}(\.\d{1,2})?$/.test(discountPercent.trim())
    ? Math.round(Number(discountPercent.trim()) * 100)
    : -1;
  const directRatesValid = useMemo(() => {
    const inp = parsePerMillionNanos(quickInputRate);
    const out = parsePerMillionNanos(quickOutputRate);
    const cached = quickCachedRate.trim() ? parsePerMillionNanos(quickCachedRate) : 0;
    return inp !== null && out !== null && cached !== null;
  }, [quickInputRate, quickOutputRate, quickCachedRate]);
  const structuredReady =
    entryMode === 'discount'
      ? discountBps >= 0 && discountBps <= 10_000
      : entryMode === 'rates'
        ? directRatesValid
        : Boolean(parseIsFresh && parsed && parsed.intent !== 'cancel_target');

  async function submitAgreement(targetStatus: 'active' | 'scheduled' | 'draft') {
    if (!windowResolution.ok) {
      setSaveError(windowResolution.error);
      return;
    }

    let termsToSave: StructuredProcurementTerm[];
    let rawExpr: string;
    let resolvedBasis: BasisKind = basisKind;
    let waitStatus: 'resolved' | 'awaiting_official_reference' = 'resolved';

    if (entryMode === 'discount') {
      if (discountBps < 0 || discountBps > 10_000) {
        setSaveError(t('Enter a discount between 0% and 100%.', '请输入 0% 到 100% 之间的比例。'));
        return;
      }
      const pctText = (discountBps / 100).toString();
      rawExpr = isZh ? `全局 ${pctText}%` : `${pctText}% of base rate`;
      termsToSave = [
        {
          term_kind: 'multiplier',
          applies_to_dimension: null,
          multiplier_num: discountBps,
          multiplier_den: 10_000,
          threshold_nanos: null,
          extra_amount_nanos: null,
          cap_tokens: null,
          cap_months: null,
          minimum_spend_nanos: null,
          account_shared: false,
          effective_from: windowResolution.startUtc,
          effective_until: windowResolution.endUtc,
          metadata: { source_clause: rawExpr, restores_at_period_end: Boolean(windowResolution.endUtc) },
        },
      ];
      if (basisKind === 'official_list' && discountBps !== 10_000) {
        waitStatus = 'awaiting_official_reference';
      }
    } else if (entryMode === 'rates') {
      const inp = parsePerMillionNanos(quickInputRate);
      const out = parsePerMillionNanos(quickOutputRate);
      const cached = quickCachedRate.trim() ? parsePerMillionNanos(quickCachedRate) : null;
      if (inp === null || out === null || (quickCachedRate.trim() && cached === null)) {
        setSaveError(t('Enter valid per-1M token prices for input and output (0 for free).', '请填写有效的每百万 token 输入与输出单价（免费填 0）。'));
        return;
      }
      resolvedBasis = 'custom_net';
      rawExpr = isZh
        ? `${[`输入 ${quickInputRate.trim()}`, `输出 ${quickOutputRate.trim()}`, ...(cached !== null ? [`缓存读取 ${quickCachedRate.trim()}`] : [])].join('，')} ${currency}/1M`
        : `${[`${currency} ${quickInputRate.trim()} in`, `${quickOutputRate.trim()} out`, ...(cached !== null ? [`${quickCachedRate.trim()} cached`] : [])].join(', ')} / 1M`;
      const mkTerm = (dim: string, nanos: number): StructuredProcurementTerm => ({
        term_kind: 'fixed_fee',
        applies_to_dimension: dim,
        multiplier_num: null,
        multiplier_den: null,
        threshold_nanos: null,
        extra_amount_nanos: nanos,
        cap_tokens: null,
        cap_months: null,
        minimum_spend_nanos: null,
        account_shared: false,
        effective_from: windowResolution.startUtc,
        effective_until: windowResolution.endUtc,
        metadata: { currency: currency.trim().toUpperCase(), rate_unit: 'per_1m_tokens' },
      });
      termsToSave = [
        mkTerm('input_tokens', inp),
        mkTerm('output_tokens', out),
        ...(cached !== null ? [mkTerm('cached_input_tokens', cached)] : []),
      ];
    } else {
      if (!parseIsFresh || !parsed) {
        setSaveError(t('Parse and review the terms before saving.', '保存前请先点击解析并核对条款。'));
        return;
      }
      if (parsed.intent === 'cancel_target') {
        setSaveError(
          t(
            'Cancellation wording cannot create a new agreement. Close this dialog and use Cancel on the active agreement.',
            '取消类表述不能新建折扣约定；请关闭弹窗并在既有生效约定上执行取消操作。',
          ),
        );
        return;
      }
      if (targetStatus !== 'draft' && (parsed.parse_status !== 'deterministic' || parsed.parse_gaps.length > 0)) {
        setSaveError(
          t(
            'Ambiguous terms cannot be published as active. Clarify the wording or save as a draft.',
            '存在未明确条款，无法直接发布生效；请补充明确表述或先存为草稿。',
          ),
        );
        return;
      }
      termsToSave = parsed.terms;
      rawExpr = expression.trim();
      if (parsed.requires_verified_official_basis && basisKind === 'official_list') {
        waitStatus = 'awaiting_official_reference';
      }
    }

    const chosenConn = editorVendorId ? connectionsById.get(editorVendorId) : undefined;
    const resolvedAccountKey = activeEditorAccountScopeKey;
    if (scopeKind === 'account' && !resolvedAccountKey) {
      setSaveError(
        t(
          'Account-wide agreements require a credential with a verified procurement account. Choose Single credential scope instead.',
          '全采购账户约定需要已核验归属账户的密钥；请改选「单把密钥」层级。',
        ),
      );
      return;
    }
    if (scopeKind === 'credential' && !chosenConn?.id && !editorVendorId) {
      setSaveError(t('Choose a credential for single-credential terms.', '单把密钥层级请选择具体密钥。'));
      return;
    }
    const aliases =
      scopeKind === 'model'
        ? modelAliasesText
            .split(/[,\n]+/)
            .map(s => s.trim())
            .filter(Boolean)
        : [];
    if (scopeKind === 'model' && aliases.length === 0) {
      setSaveError(t('Specify at least one model alias for a model-scoped agreement.', '模型级约定请至少填写一个模型名称。'));
      return;
    }

    const startIso = windowResolution.startUtc;
    const effectiveStatus =
      targetStatus === 'draft'
        ? 'draft'
        : Date.parse(startIso) > Date.now()
          ? 'scheduled'
          : 'active';

    setSaving(true);
    setSaveError('');
    try {
      const response = await authenticatedFetch(
        `/api/v1/admin/providers/${encodeURIComponent(providerId)}/agreements`,
        {
          method: 'POST',
          headers: {
            authorization: `Bearer ${token}`,
            'content-type': 'application/json',
          },
          body: JSON.stringify({
            vendor_id: scopeKind === 'account' ? null : chosenConn?.id ?? (editorVendorId || null),
            vendor_revision: scopeKind === 'account' ? null : chosenConn?.revision ?? null,
            account_scope_key: resolvedAccountKey,
            scope_kind: scopeKind,
            model_aliases: aliases,
            basis_kind: resolvedBasis,
            currency: currency.trim().toUpperCase(),
            timezone: windowResolution.timezone,
            effective_from: startIso,
            effective_until: windowResolution.endUtc,
            status: effectiveStatus,
            pricing_wait_status: waitStatus,
            expected_revision: expectedRevision,
            raw_expression: rawExpr,
            terms: termsToSave,
            idempotency_key: idempotencyKeyRef.current,
          }),
        },
      );
      if (response.status === 409) {
        const body = (await response.json().catch(() => undefined)) as ConflictPayload | undefined;
        if (body?.active_agreement) {
          setConflictActive(body.active_agreement);
          setExpectedRevision(body.active_agreement.revision);
          idempotencyKeyRef.current = crypto.randomUUID();
          setSaveError(
            t(
              'Another window updated this agreement. Your draft is preserved; review the latest active version below before confirming.',
              '另一窗口已更新该采购约定。你的输入已保留，请在下方核对最新生效版本后再明确确认。',
            ),
          );
          return;
        }
        setSaveError(
          formatUserFacingError(
            body?.error?.message || '',
            t('This agreement was updated elsewhere. Review the latest version and try again.', '该采购约定已在别处更新，请核对最新版本后重试。'),
          ),
        );
        return;
      }
      if (!response.ok) {
        const body = (await response.json().catch(() => undefined)) as ConflictPayload | undefined;
        setSaveError(
          formatUserFacingError(
            body?.error?.message || '',
            t('Could not save procurement agreement.', '无法保存采购约定。'),
          ),
        );
        return;
      }
      const savedBody = (await response.json().catch(() => undefined)) as ConflictPayload | undefined;
      const resumedCount = Array.isArray(savedBody?.resumed_verification_jobs)
        ? savedBody.resumed_verification_jobs.length
        : 0;
      setEditorOpen(false);
      setConflictActive(null);
      setNotice(
        effectiveStatus === 'draft'
          ? t('Procurement agreement saved as draft. Existing active terms remain unchanged.', '采购约定草稿已保存，既有生效约定保持不变。')
          : resumedCount > 0
            ? format('Agreement saved and automatically resumed model verification for {0} key(s).', [resumedCount])
            : t('Agreement saved. Checking applicable rates against verified pricing evidence.', '约定已保存，正在核对实际费率。'),
      );
      if (onChanged) onChanged();
      else void loadAgreements(true);
      window.dispatchEvent(new Event('niu:provider-connections-updated'));
    } catch (cause) {
      setSaveError(
        formatUserFacingError(
          cause instanceof Error ? cause.message : '',
          t('Could not save procurement agreement.', '无法保存采购约定。'),
        ),
      );
    } finally {
      setSaving(false);
    }
  }

  async function confirmCancelAgreement() {
    if (!cancelTarget) return;
    setCancelling(true);
    setCancelError('');
    try {
      await request<{ data: ProcurementAgreementRecord }>(
        token,
        `/api/v1/admin/providers/${encodeURIComponent(providerId)}/agreements/${encodeURIComponent(cancelTarget.id)}/cancel`,
        'POST',
        { expected_revision: cancelTarget.revision },
      );
      setCancelTarget(null);
      setNotice(t('Procurement agreement cancelled. No replacement discount was created.', '已取消该采购约定，未新建任何替代折扣。'));
      if (onChanged) onChanged();
      else void loadAgreements(true);
    } catch (cause) {
      setCancelError(
        cause instanceof VendorRequestError
          ? cause.message
          : t('Could not cancel this agreement.', '无法取消该采购约定。'),
      );
    } finally {
      setCancelling(false);
    }
  }

  function preventInputEnter(event: FormEvent | React.KeyboardEvent<HTMLInputElement>) {
    if ('key' in event && event.key === 'Enter') {
      event.preventDefault();
    }
  }

  const activeForEditorScope = useMemo(() => {
    const aliases = modelAliasesText.split(/[,\n]+/).map(value=>value.trim()).filter(Boolean);
    return agreements.find(a => {
      if (a.scope_kind !== scopeKind || (a.status !== 'active' && a.status !== 'scheduled')) return false;
      if (scopeKind === 'account') return !!activeEditorAccountScopeKey && a.account_scope_key === activeEditorAccountScopeKey;
      if (!editorVendorId || a.vendor_id !== editorVendorId) return false;
      return scopeKind !== 'model' || (a.model_aliases?.length === aliases.length && aliases.every(alias => a.model_aliases?.includes(alias)));
    }) ?? null;
  }, [agreements, editorVendorId, scopeKind, activeEditorAccountScopeKey, modelAliasesText]);

  const activeFilterLabel = useMemo(() => {
    if (!selectedVendorId) return t('All credentials & accounts', '全部密钥与采购账户');
    const c = connectionsById.get(selectedVendorId);
    if (!c) return t('Selected credential', '当前密钥');
    return formatConnectionTag(c);
  }, [selectedVendorId, connectionsById, t]);

  return (
    <section
      className="mb-6 space-y-4"
      aria-labelledby="procurement-agreements-heading"
      data-testid="provider-procurement-agreements"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-0.5">
          <h2 id="procurement-agreements-heading" className="text-[15px] font-semibold">
            {t('Procurement agreements', '采购约定')}
          </h2>
          <p className="text-xs text-muted-foreground">
            {t(
              'Account-scoped discounts or net rates. Selling prices stay unchanged.',
              '按账户与密钥隔离的采购折扣或净价，不影响客户售价。',
            )}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {connections.length > 0 && (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button type="button" variant="outline" size="sm" className="gap-1.5 font-normal">
                  <span className="max-w-48 truncate">{activeFilterLabel}</span>
                  <IconChevronDown size={14} aria-hidden="true" />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuRadioGroup value={selectedVendorId} onValueChange={setSelectedVendorId}>
                  <DropdownMenuRadioItem value="">
                    {t('All credentials & accounts', '全部密钥与采购账户')}
                  </DropdownMenuRadioItem>
                  {connections.map(conn => {
                    const label = formatConnectionTag(conn);
                    return (
                      <DropdownMenuRadioItem key={conn.id} value={conn.id}>
                        {label}
                      </DropdownMenuRadioItem>
                    );
                  })}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          )}

          <Button
            type="button"
            variant="outline"
            size="sm"
            aria-pressed={includeInactive}
            onClick={() => setIncludeInactive(v => !v)}
          >
            {t('History', '历史记录')}
          </Button>

          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            disabled={loading}
            aria-label={t('Refresh agreements', '刷新采购约定')}
            onClick={() => void loadAgreements(true)}
          >
            <IconRefresh size={15} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
          </Button>

          <Button
            type="button"
            size="sm"
            onClick={event => {
              openerRef.current = event.currentTarget;
              openEditor(null);
            }}
          >
            <IconPlus size={15} aria-hidden="true" />
            <span>{t('Add agreement', '新增采购约定')}</span>
          </Button>
        </div>
      </div>

      {notice && (
        <Alert data-testid="agreement-saved-notice">
          <IconCheck className="size-4" aria-hidden="true" />
          <AlertDescription>{notice}</AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert variant="destructive">
          <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
            <span>{error}</span>
            <Button type="button" variant="outline" size="sm" onClick={() => void loadAgreements(true)}>
              {t('Retry', '重试')}
            </Button>
          </AlertDescription>
        </Alert>
      )}

      {loading && agreements.length === 0 ? (
        <TableSkeleton columns={5} rows={4} label={t('Loading agreements…', '正在加载采购约定…')} />
      ) : agreements.length === 0 ? (
        <Empty className="min-h-32 bg-transparent py-5">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <IconFileDescription size={18} aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle>{t('No custom procurement agreements', '暂无自定义采购约定')}</EmptyTitle>
            <EmptyDescription>
              {t(
                'List prices apply by default. Add an agreement only for private discounts or net rates.',
                '默认沿用公开价；仅在有私约折扣或固定净价时补充。',
              )}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <div className="overflow-x-auto">
          <Table aria-label={t('Procurement agreements', '采购约定')}>
            <TableHeader>
              <TableRow>
                <TableHead>{t('Account / Scope', '账户与范围')}</TableHead>
                <TableHead>{t('Terms & basis', '约定条款与基准')}</TableHead>
                <TableHead>{t('Effective window', '生效区间')}</TableHead>
                <TableHead>{t('Status', '状态')}</TableHead>
                <TableHead className="text-right">{t('Actions', '操作')}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {agreements.map(row => {
                const badge = statusBadge(row.status, t);
                const termsList = Array.isArray(row.terms_json)
                  ? (row.terms_json as StructuredProcurementTerm[])
                  : [];
                const canMutate = row.status === 'active' || row.status === 'scheduled' || row.status === 'draft';
                return (
                  <TableRow
                    key={row.id}
                    className={canMutate ? 'group/row cursor-pointer' : undefined}
                    onClick={
                      canMutate
                        ? event => {
                            if (shouldIgnoreRowNavigation(event)) return;
                            openerRef.current = event.currentTarget.querySelector('button');
                            openEditor(row);
                          }
                        : undefined
                    }
                  >
                    <TableCell data-label={t('Account / Scope', '账户与范围')} className="align-top whitespace-normal">
                      <p className={`font-medium text-foreground${canMutate ? ' group-hover/row:underline underline-offset-4' : ''}`}>{scopeLabel(row, connections, connectionsById, t, format)}</p>
                      <p className="mt-0.5 text-xs text-muted-foreground">
                        {basisLabel(row.basis_kind, t)} · {row.currency}
                      </p>
                    </TableCell>
                    <TableCell data-label={t('Terms & basis', '约定条款与基准')} className="align-top whitespace-normal">
                      {termsList.length > 0 ? (
                        <ul className="space-y-0.5 text-sm">
                          {(() => {
                            const seenTerms = new Map<string, number>();
                            return termsList.map(term => {
                              const base = `${row.id}:${JSON.stringify(term)}`;
                              const count = (seenTerms.get(base) ?? 0) + 1;
                              seenTerms.set(base, count);
                              return <li key={count === 1 ? base : `${base}#${count}`}>{summarizeTerm(term, row.currency, t, format, isZh)}</li>;
                            });
                          })()}
                        </ul>
                      ) : (
                        <p className="text-sm text-muted-foreground">
                          {row.raw_expression || t('Structured contract', '结构化合同')}
                        </p>
                      )}
                      {row.raw_expression && termsList.length > 0 && !/^(?:全局\s+[\d.]+%|[\d.]+%\s+of base rate|(?:输入|USD|CNY|EUR)\s+[\d.]+.*(?:\/1M|\/ 1M))$/.test(row.raw_expression.trim()) && (
                        <p className="mt-1 text-xs text-muted-foreground">
                          {t('Source wording:', '约定原文：')} {row.raw_expression}
                        </p>
                      )}
                      {row.pricing_wait_status === 'awaiting_official_reference' && (
                        <p className="mt-1 text-xs text-amber-700 dark:text-amber-400">
                          {t('Awaiting official list reference price', '等待官方公开基准价核对')}
                        </p>
                      )}
                    </TableCell>
                    <TableCell data-label={t('Effective window', '生效区间')} className="align-top whitespace-normal text-xs text-muted-foreground tabular-nums">
                      {formatDateWindow(row.effective_from, row.effective_until, row.timezone, format)}
                    </TableCell>
                    <TableCell data-label={t('Status', '状态')} className="align-top whitespace-nowrap">
                      <Badge variant={badge.variant} className="font-normal">
                        {badge.label}
                      </Badge>
                    </TableCell>
                    <TableCell data-label={t('Actions', '操作')} className="align-top whitespace-nowrap text-right">
                      {canMutate ? (
                        <div className="flex justify-end gap-1.5">
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={event => {
                              openerRef.current = event.currentTarget;
                              openEditor(row);
                            }}
                          >
                            {t('Edit', '修改')}
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            onClick={event => {
                              openerRef.current = event.currentTarget;
                              setCancelError('');
                              setCancelTarget(row);
                            }}
                          >
                            <IconBan size={14} aria-hidden="true" />
                            <span>{t('Cancel', '取消约定')}</span>
                          </Button>
                        </div>
                      ) : (
                        <span className="text-xs text-muted-foreground">—</span>
                      )}
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </div>
      )}

      {/* Single-level Edit / Create Procurement Agreement Dialog */}
      <Dialog
        open={editorOpen}
        onOpenChange={open => {
          if (!saving && !parsing && !open) setEditorOpen(false);
        }}
      >
        <DialogContent
          className="sm:max-w-xl"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{expectedRevision == null ? t('Add agreement','新增采购约定') : t('Edit agreement', '修改采购约定')}</DialogTitle>
            <DialogDescription>
              {(() => {
                const targetConn = editorVendorId ? connectionsById.get(editorVendorId) : undefined;
                const scopeHint =
                  scopeKind === 'account'
                    ? t('Account-wide', '全采购账户')
                    : scopeKind === 'model' && modelAliasesText.trim()
                      ? modelAliasesText.trim()
                      : targetConn?.identity?.short_label || targetConn?.name || t('Selected key', '当前密钥');
                return t(
                  `${scopeHint} · Affects provider cost only. Selling prices stay unchanged.`,
                  `${scopeHint} · 仅影响采购成本，客户售价不变。`,
                );
              })()}
            </DialogDescription>
          </DialogHeader>

          <div className="space-y-4">
            {/* Structured input FIRST — NLP parsing is an optional tab for complex contract wording */}
            <fieldset className="m-0 flex flex-wrap gap-1.5 border-0 border-b border-border/60 p-0 pb-3" aria-label={t('Agreement input mode', '约定录入方式')}>
              {([
                ['discount', 'Discount %', '快捷折扣'],
                ['rates', 'Per-1M rates', '固定单价'],
                ['text', 'Parse wording', '文本解析'],
              ] as const).map(([key, en, zh]) => (
                <Button
                  key={key}
                  type="button"
                  size="sm"
                  variant={entryMode === key ? 'secondary' : 'ghost'}
                  aria-pressed={entryMode === key}
                  disabled={saving || parsing}
                  onClick={() => { setEntryMode(key); setSaveError(''); setParseError(''); }}
                >
                  {t(en, zh)}
                </Button>
              ))}
            </fieldset>

            {entryMode === 'discount' && (
              <div className="space-y-2.5">
                <Label htmlFor="agreement-discount-pct">
                  {t('Percent of base price paid (90 = 10% off)', '按基准价支付比例（90 = 打 9 折）')}
                </Label>
                <div className="flex flex-wrap items-center gap-2">
                  {['95', '90', '80', '70'].map(v => (
                    <Button
                      key={v}
                      type="button"
                      size="sm"
                      variant={discountPercent === v ? 'secondary' : 'outline'}
                      aria-pressed={discountPercent === v}
                      disabled={saving}
                      onClick={() => { setDiscountPercent(v); setSaveError(''); }}
                    >
                      {t(`${100 - Number(v)}% off`, `${Number(v) / 10} 折`)}
                    </Button>
                  ))}
                  <Input
                    id="agreement-discount-pct"
                    className="w-24 tabular-nums"
                    inputMode="decimal"
                    disabled={saving}
                    aria-invalid={Boolean(discountPercent.trim()) && (discountBps < 0 || discountBps > 10_000)}
                    value={discountPercent}
                    onKeyDown={preventInputEnter}
                    onChange={e => { setDiscountPercent(e.target.value); setSaveError(''); }}
                    placeholder={t('e.g. 90', '如 90')}
                  />
                  <span className="text-sm text-muted-foreground">%</span>
                </div>
                {discountPercent.trim() && (discountBps < 0 || discountBps > 10_000) ? (
                  <p className="text-xs text-destructive" role="alert">
                    {t('Enter a number between 0 and 100 (up to 2 decimals).', '请输入 0 至 100 之间的数字（最多 2 位小数）。')}
                  </p>
                ) : discountBps >= 0 && discountBps <= 10_000 ? (
                  <p className="text-xs text-muted-foreground tabular-nums">
                    {t(
                      `You pay ${discountBps / 100}% (${(10_000 - discountBps) / 100}% off)`,
                      `实付 ${discountBps / 100}%（立省 ${(10_000 - discountBps) / 100}%）`,
                    )} · {basisLabel(basisKind, t)} · {currency}
                  </p>
                ) : null}
              </div>
            )}

            {entryMode === 'rates' && (
              <div className="space-y-2">
                <div className="grid gap-3 sm:grid-cols-3">
                  <div className="grid gap-1.5">
                    <Label htmlFor="quick-input-rate" className="text-xs">{t(`Input / 1M (${currency})`, `输入 / 百万 (${currency})`)}</Label>
                    <Input
                      id="quick-input-rate"
                      type="text"
                      inputMode="decimal"
                      value={quickInputRate}
                      disabled={saving}
                      onKeyDown={preventInputEnter}
                      onChange={e => { setQuickInputRate(e.target.value); setSaveError(''); }}
                      placeholder="1"
                    />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="quick-output-rate" className="text-xs">{t(`Output / 1M (${currency})`, `输出 / 百万 (${currency})`)}</Label>
                    <Input
                      id="quick-output-rate"
                      type="text"
                      inputMode="decimal"
                      value={quickOutputRate}
                      disabled={saving}
                      onKeyDown={preventInputEnter}
                      onChange={e => { setQuickOutputRate(e.target.value); setSaveError(''); }}
                      placeholder="2"
                    />
                  </div>
                  <div className="grid gap-1.5">
                    <Label htmlFor="quick-cached-rate" className="text-xs">{t(`Cached / 1M (opt.)`, `缓存读取 / 百万 (选填)`)}</Label>
                    <Input
                      id="quick-cached-rate"
                      type="text"
                      inputMode="decimal"
                      value={quickCachedRate}
                      disabled={saving}
                      onKeyDown={preventInputEnter}
                      onChange={e => { setQuickCachedRate(e.target.value); setSaveError(''); }}
                      placeholder="0.2"
                    />
                  </div>
                </div>
                <p className="text-xs text-muted-foreground">
                  {t('Saved as fixed per-1M rates (0 for free; blank cached uses input rate).', '按固定单价保存（免费填 0；缓存留空则不单设）。')}
                </p>
              </div>
            )}

            {entryMode === 'text' && (
              <div className="grid gap-1.5">
                <Label htmlFor="agreement-expression">{t('Contract wording', '合同或约定原文')}</Label>
                <Textarea
                  id="agreement-expression"
                  rows={3}
                  autoFocus
                  value={expression}
                  disabled={saving}
                  onChange={e => setExpression(e.target.value)}
                  placeholder={t(
                    'e.g. 20% off list price, monthly minimum $500',
                    '例如：本月输入八折，图片原价；月最低消费 500 美元',
                  )}
                />
                <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                  <p className="text-xs text-muted-foreground">
                    {t('Use for tiered caps, minimums, or multi-clause terms.', '适用于阶梯封顶、保底消费或多条款原文。')}
                  </p>
                  <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    disabled={parsing || saving || !expression.trim() || !windowResolution.ok}
                    onClick={() => void runParsePreview()}
                  >
                    <IconSparkles size={14} aria-hidden="true" />
                    <span>{parsing ? t('Parsing…', '解析中…') : t('Parse & preview', '解析并预览')}</span>
                  </Button>
                </div>
              </div>
            )}

            {/* Scope / Basis / Effective window / Timezone collapsed by default; auto-open when invalid */}
            <details
              open={!windowResolution.ok || undefined}
              className="border-t border-border/60 pt-3 text-sm"
            >
              <summary className="cursor-pointer select-none text-xs text-muted-foreground hover:text-foreground">
                {t(
                  `Scope, currency & dates · ${basisLabel(entryMode === 'rates' ? 'custom_net' : basisKind, t)} · ${currency} · ${timezone}`,
                  `适用范围、币种与日期 · ${basisLabel(entryMode === 'rates' ? 'custom_net' : basisKind, t)} · ${currency} · ${timezone}`,
                )}
              </summary>
              <div className="mt-3 space-y-3">
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="grid gap-1.5">
                <Label>{t('Applies to', '适用范围')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={saving}>
                      <span>
                        {scopeKind === 'credential'
                          ? t('Single key', '单把密钥')
                          : scopeKind === 'model'
                            ? t('Specific models', '指定模型')
                            : t('All keys in account', '全采购账户')}
                      </span>
                      <IconChevronDown size={14} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuRadioGroup value={scopeKind} onValueChange={v => {
                      const next = v as ScopeKind;
                      setScopeKind(next);
                      if (next === 'account') {
                        setEditorVendorId('');
                      } else if (!editorVendorId && connections[0]) {
                        setEditorVendorId(connections[0].id);
                        setEditorAccountScopeKey(connections[0].identity?.account_scope_key ?? null);
                      }
                    }}>
                      <DropdownMenuRadioItem value="credential">{t('Single key', '单把密钥')}</DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="account" disabled={!activeEditorAccountScopeKey}>
                        {t('All keys in account', '全采购账户')}
                      </DropdownMenuRadioItem>
                      <DropdownMenuRadioItem value="model">{t('Specific models', '指定模型')}</DropdownMenuRadioItem>
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>

              {scopeKind !== 'account' ? (
                <div className="grid gap-1.5">
                  <Label>{t('API key', '适用密钥')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={saving}>
                        <span className="truncate">
                          {editorVendorId
                            ? (() => {
                                const c = connectionsById.get(editorVendorId);
                                return c ? formatConnectionTag(c) : t('Selected key', '当前密钥');
                              })()
                            : t('Choose a key', '选择密钥')}
                        </span>
                        <IconChevronDown size={14} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup
                        value={editorVendorId}
                        onValueChange={val => {
                          setEditorVendorId(val);
                          const nextConn = val ? connectionsById.get(val) : undefined;
                          setEditorAccountScopeKey(nextConn?.identity?.account_scope_key ?? null);
                        }}
                      >
                        {connections.map(conn => (
                          <DropdownMenuRadioItem key={conn.id} value={conn.id}>
                            {formatConnectionTag(conn)}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              ) : (
                <div className="grid gap-1.5">
                  <Label>{t('Pricing basis', '价格基准')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={saving}>
                        <span>{basisLabel(basisKind, t)}</span>
                        <IconChevronDown size={14} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={basisKind} onValueChange={v => setBasisKind(v as BasisKind)}>
                        <DropdownMenuRadioItem value="official_list">{t('Official list price', '原厂公开价')}</DropdownMenuRadioItem>
                        <DropdownMenuRadioItem value="channel_advertised">{t('Channel published price', '渠道公开价')}</DropdownMenuRadioItem>
                        <DropdownMenuRadioItem value="custom_net">{t('Custom net contract', '净价合同')}</DropdownMenuRadioItem>
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              )}
            </div>

            <div className="grid gap-3 sm:grid-cols-3">
              <div className="grid gap-1.5">
                <Label htmlFor="agreement-effective-from">{t('Start date', '生效日期')}</Label>
                <Input
                  id="agreement-effective-from"
                  type={/^\d{4}-\d{2}-\d{2}$/.test(effectiveFrom.trim()) || !effectiveFrom.trim() ? 'date' : 'text'}
                  value={effectiveFrom}
                  disabled={saving}
                  onKeyDown={preventInputEnter}
                  onChange={e => setEffectiveFrom(e.target.value)}
                  placeholder={t('YYYY-MM-DD', 'YYYY-MM-DD')}
                />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor="agreement-effective-until">{t('End date (stops before)', '结束日期（不含当天）')}</Label>
                <Input
                  id="agreement-effective-until"
                  type={/^\d{4}-\d{2}-\d{2}$/.test(effectiveUntil.trim()) || !effectiveUntil.trim() ? 'date' : 'text'}
                  value={effectiveUntil}
                  disabled={saving}
                  onKeyDown={preventInputEnter}
                  onChange={e => setEffectiveUntil(e.target.value)}
                  placeholder={t('YYYY-MM-DD', 'YYYY-MM-DD')}
                />
              </div>
              <div className="grid gap-1.5">
                <Label>{t('Currency', '币种')}</Label>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={saving}>
                      <span>{currency}</span>
                      <IconChevronDown size={14} aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuRadioGroup value={currency} onValueChange={setCurrency}>
                      {SUPPORTED_AGREEMENT_CURRENCIES.map(item => (
                        <DropdownMenuRadioItem key={item.code} value={item.code}>
                          {t(item.labelEn, item.labelZh)}
                        </DropdownMenuRadioItem>
                      ))}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
            </div>

            <div className="grid gap-3 sm:grid-cols-2">
              {scopeKind !== 'account' && (
                <div className="grid gap-1.5">
                  <Label>{t('Pricing basis', '价格基准')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button type="button" variant="outline" className="w-full justify-between font-normal" disabled={saving}>
                        <span>{basisLabel(basisKind, t)}</span>
                        <IconChevronDown size={14} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="start">
                      <DropdownMenuRadioGroup value={basisKind} onValueChange={v => setBasisKind(v as BasisKind)}>
                        <DropdownMenuRadioItem value="official_list">{t('Official list price', '原厂公开价')}</DropdownMenuRadioItem>
                        <DropdownMenuRadioItem value="channel_advertised">{t('Channel published price', '渠道公开价')}</DropdownMenuRadioItem>
                        <DropdownMenuRadioItem value="custom_net">{t('Custom net contract', '净价合同')}</DropdownMenuRadioItem>
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              )}

              <div className="grid gap-1.5">
                <Label htmlFor="agreement-timezone">{t('Billing timezone', '账期时区')}</Label>
                <div className="flex gap-1.5">
                  <Input
                    id="agreement-timezone"
                    value={timezone}
                    disabled={saving}
                    onKeyDown={preventInputEnter}
                    onChange={e => setTimezone(e.target.value)}
                    placeholder={t('e.g. Asia/Shanghai', '例如 Asia/Shanghai')}
                    className="min-w-0 flex-1"
                  />
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={saving}
                        aria-label={t('Choose common timezone', '选择常用时区')}
                      >
                        <IconChevronDown size={14} aria-hidden="true" />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuRadioGroup value={timezone} onValueChange={setTimezone}>
                        {COMMON_IANA_TIMEZONES.map(tz => (
                          <DropdownMenuRadioItem key={tz} value={tz}>
                            {tz}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
                </div>
              </div>
            </div>

            {scopeKind === 'model' && (
              <div className="grid gap-1.5">
                <Label htmlFor="agreement-models">{t('Model aliases (comma-separated)', '适用模型（逗号分隔）')}</Label>
                <Input
                  id="agreement-models"
                  value={modelAliasesText}
                  disabled={saving}
                  onKeyDown={preventInputEnter}
                  onChange={e => setModelAliasesText(e.target.value)}
                  placeholder={t('e.g. gemini-2.5-flash-lite', '例如：gemini-2.5-flash-lite')}
                />
              </div>
            )}
              </div>
            </details>

            {!windowResolution.ok && (
              <Alert variant="destructive" data-testid="agreement-window-error">
                <AlertDescription>{windowResolution.error}</AlertDescription>
              </Alert>
            )}

            {discoveredCandidates.filter(c => !c.callable_ready && !c.operator_disabled && !c.health_isolated && (!editorVendorId || c.vendor_id === editorVendorId)).length > 0 && (
              <p className="text-xs text-muted-foreground">
                {format('Applies to discovered model(s): {0}', [
                  discoveredCandidates
                    .filter(c => !c.callable_ready && !c.operator_disabled && !c.health_isolated && (!editorVendorId || c.vendor_id === editorVendorId))
                    .map(c => c.upstream_model || c.model_alias)
                    .slice(0, 6)
                    .join(', '),
                ])}
              </p>
            )}

            {entryMode === 'text' && parseError && (
              <Alert variant="destructive">
                <AlertDescription>{parseError}</AlertDescription>
              </Alert>
            )}

            {(() => {
              const existingActive = conflictActive ?? activeForEditorScope;
              if (!existingActive || (entryMode === 'text' && parsed)) return null;
              return (
                <div className="rounded-md border border-border/60 bg-muted/30 px-3 py-2 text-xs text-muted-foreground">
                  <p className="font-medium text-foreground">
                    {conflictActive
                      ? t('Latest active version on server', '服务器当前生效约定')
                      : t('Currently active on this scope', '该范围当前生效约定')}
                  </p>
                  <p className="mt-0.5">
                    {(existingActive.terms_json?.length
                      ? existingActive.terms_json
                          .map(term => summarizeTerm(term, existingActive.currency, t, format, isZh))
                          .join(' · ')
                      : existingActive.raw_expression || t('Existing structured terms', '既有结构化约定'))}{' '}
                    ·{' '}
                    {formatDateWindow(
                      existingActive.effective_from,
                      existingActive.effective_until,
                      existingActive.timezone,
                      format,
                    )}
                  </p>
                </div>
              );
            })()}

            {entryMode === 'text' && parsed && (
              <div
                className="space-y-3 rounded-[var(--radius-panel)] border border-border/70 bg-muted/30 p-3.5 text-sm"
                data-testid="agreement-parse-preview"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-medium">
                    {t('Parsed contract preview', '解析核对预览')}
                  </span>
                  <Badge
                    variant={
                      parsed.intent === 'cancel_target'
                        ? 'destructive'
                        : parsed.parse_status === 'deterministic' && parsed.parse_gaps.length === 0
                          ? 'default'
                          : 'outline'
                    }
                  >
                    {parsed.intent === 'cancel_target'
                      ? t('Cancellation intent', '取消意图')
                      : parsed.parse_status === 'deterministic' && parsed.parse_gaps.length === 0
                        ? t('Deterministic · ready to confirm', '条款明确 · 可确认')
                        : t('Needs clarification · draft only', '条款未明确 · 仅可存草稿')}
                  </Badge>
                </div>

                {!parseIsFresh && (
                  <p className="text-xs text-amber-700 dark:text-amber-400">
                    {t('Wording or dates changed since last parse. Click Parse & preview again.', '原文或日期已更改，请重新点击「解析并预览」。')}
                  </p>
                )}

                {/* Explicitly list all resolved scope/basis/window parameters in review */}
                {windowResolution.ok && (() => {
                  const editorConnection = editorVendorId ? connectionsById.get(editorVendorId) : undefined;
                  return (
                    <div className="grid gap-1 rounded-md border border-border/50 bg-background/70 px-3 py-2 text-xs text-muted-foreground">
                      <p>
                        <span className="font-medium text-foreground">{t('Scope:', '适用范围：')}</span>{' '}
                        {editorConnection
                          ? formatConnectionTag(editorConnection)
                          : t('Provider account scope', '供应商账户范围')}{' '}
                        · {basisLabel(basisKind, t)} · {currency}
                      </p>
                      <p className="tabular-nums" data-testid="agreement-window-preview">
                        {windowResolution.endUtc
                          ? format('Effective window [{0}, {1}) in {2} · UTC {3} to {4}', [
                              windowResolution.startNormalized,
                              windowResolution.endNormalized ?? '',
                              windowResolution.timezone,
                              windowResolution.startUtc,
                              windowResolution.endUtc,
                            ])
                          : format('Effective from {0} in {1} · UTC {2} (ongoing)', [
                              windowResolution.startNormalized,
                              windowResolution.timezone,
                              windowResolution.startUtc,
                            ])}
                      </p>
                    </div>
                  );
                })()}

                {parsed.terms.length > 0 && (
                  <ul className="list-disc space-y-1 pl-5 text-xs">
                    {(() => {
                      const seenTerms = new Map<string, number>();
                      return parsed.terms.map(term => {
                        const base = JSON.stringify(term);
                        const count = (seenTerms.get(base) ?? 0) + 1;
                        seenTerms.set(base, count);
                        return <li key={count === 1 ? base : `${base}#${count}`}>{summarizeTerm(term, currency, t, format, isZh)}</li>;
                      });
                    })()}
                  </ul>
                )}

                {parsed.parse_gaps.length > 0 && (
                  <div className="space-y-1 rounded-md border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs text-amber-900 dark:text-amber-200">
                    <p className="font-medium">{t('Missing or ambiguous details:', '以下条款仍需明确：')}</p>
                    <ul className="list-disc space-y-0.5 pl-4">
                      {(() => {
                        const seenGaps = new Map<string, number>();
                        return parsed.parse_gaps.map(gap => {
                          const count = (seenGaps.get(gap) ?? 0) + 1;
                          seenGaps.set(gap, count);
                          return <li key={count === 1 ? gap : `${gap}#${count}`}>{localizeParseGap(gap, t)}</li>;
                        });
                      })()}
                    </ul>
                  </div>
                )}

                {(() => {
                  const existingActive = conflictActive ?? activeForEditorScope;
                  if (!existingActive) return null;
                  return (
                    <div className="border-t border-border/60 pt-2 text-xs text-muted-foreground">
                      <p className="font-medium text-foreground">
                        {conflictActive
                          ? t('Latest active version on server', '服务器当前生效约定')
                          : t('Currently active on this scope', '该范围当前生效约定')}
                      </p>
                      <p className="mt-0.5">
                        {(existingActive.terms_json?.length
                          ? existingActive.terms_json
                              .map(term => summarizeTerm(term, existingActive.currency, t, format, isZh))
                              .join(' · ')
                          : existingActive.raw_expression ||
                            t('Existing structured terms', '既有结构化约定'))}{' '}
                        ·{' '}
                        {formatDateWindow(
                          existingActive.effective_from,
                          existingActive.effective_until,
                          existingActive.timezone,
                          format,
                        )}
                      </p>
                    </div>
                  );
                })()}
              </div>
            )}

            {saveError && (
              <Alert variant="destructive">
                <AlertTitle>{conflictActive ? t('Revision conflict', '版本冲突') : t('Could not save', '无法保存')}</AlertTitle>
                <AlertDescription>{saveError}</AlertDescription>
              </Alert>
            )}
          </div>

          <DialogFooter className="flex-wrap gap-2">
            <Button type="button" variant="outline" disabled={saving} onClick={() => setEditorOpen(false)}>
              {t('Cancel', '取消')}
            </Button>
            {entryMode === 'text' && parseIsFresh && parsed && parsed.intent !== 'cancel_target' && (
              <Button
                type="button"
                variant="outline"
                disabled={saving || !windowResolution.ok}
                onClick={() => void submitAgreement('draft')}
              >
                {t('Save as draft', '存为草稿')}
              </Button>
            )}
            <Button
              type="button"
              disabled={
                saving ||
                !windowResolution.ok ||
                !structuredReady ||
                (entryMode === 'text' &&
                  (parsed?.parse_status !== 'deterministic' ||
                    parsed.parse_gaps.length > 0))
              }
              onClick={() => void submitAgreement('active')}
            >
              {saving
                ? t('Saving…', '保存中…')
                : conflictActive
                  ? t('Confirm over latest version', '按最新版本确认约定')
                  : t('Save agreement', '保存约定')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Single-level Cancel Agreement Confirmation Dialog */}
      <Dialog
        open={Boolean(cancelTarget)}
        onOpenChange={open => {
          if (!cancelling && !open) setCancelTarget(null);
        }}
      >
        <DialogContent
          className="sm:max-w-md"
          onCloseAutoFocus={event => {
            if (openerRef.current?.isConnected) {
              event.preventDefault();
              openerRef.current.focus();
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{t('Cancel procurement agreement', '取消采购约定')}</DialogTitle>
            <DialogDescription>
                {cancelTarget
                  ? t(
                      `Stop applying this agreement (${scopeLabel(cancelTarget, connections, connectionsById, t, format)}) to future requests? Past usage isn’t changed.`,
                      `停止将此约定（${scopeLabel(cancelTarget, connections, connectionsById, t, format)}）用于后续请求？历史用量不受影响。`,
                    )
                  : t('Stop applying this agreement to future requests? Past usage isn’t changed.', '停止将此约定用于后续请求？历史用量不受影响。')}
            </DialogDescription>
          </DialogHeader>
          {cancelError && (
            <Alert variant="destructive">
              <AlertDescription>{cancelError}</AlertDescription>
            </Alert>
          )}
          <DialogFooter>
            <Button type="button" variant="outline" disabled={cancelling} onClick={() => setCancelTarget(null)}>
              {t('Keep agreement', '保留约定')}
            </Button>
            <Button type="button" variant="destructive" disabled={cancelling} onClick={() => void confirmCancelAgreement()}>
              {cancelling ? t('Cancelling…', '取消中…') : t('Confirm cancellation', '确认取消约定')}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
