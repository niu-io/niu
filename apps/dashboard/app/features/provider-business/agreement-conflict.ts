import type {
  ProviderCurrentActiveAgreement,
  ProviderProcurementTermsPreviewResponse,
  ProviderProcurementTermsRecord,
} from '@/features/providers/api';
import { formatLocalizedMessage, translateUI, type Locale } from '@/shell/ui-locale';

type PreviewData = ProviderProcurementTermsPreviewResponse['data'];

function normalizeOptionalBigInt(value: string | number | null | undefined): bigint | null {
  if (value == null) return null;
  const s = String(value).trim();
  if (!s || !/^-?\d+$/.test(s)) return null;
  return BigInt(s);
}

function sameOptionalBigInt(
  a: string | number | null | undefined,
  b: string | number | null | undefined,
): boolean {
  return normalizeOptionalBigInt(a) === normalizeOptionalBigInt(b);
}

function normalizeQualifiers(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return Array.from(
    new Set(
      raw
        .filter((item): item is string => typeof item === 'string' && item.trim().length > 0)
        .map(item => item.trim()),
    ),
  ).sort();
}

function sameEffectiveWindow(live: ProviderCurrentActiveAgreement, proposed: PreviewData): boolean {
  const liveUntil = live.effective_until ? Date.parse(live.effective_until) : null;
  const propUntil = proposed.effective_until ? Date.parse(proposed.effective_until) : null;
  if ((liveUntil == null) !== (propUntil == null)) return false;
  if (liveUntil != null && propUntil != null && liveUntil !== propUntil) return false;

  const nowMs = Date.now();
  const liveFromMs = Date.parse(live.effective_from);
  const propIsFuture = Boolean(proposed.effective_from_is_future);
  const liveIsFuture = Number.isFinite(liveFromMs) && liveFromMs > nowMs + 60_000;

  if (propIsFuture !== liveIsFuture) return false;
  if (!propIsFuture && !liveIsFuture) {
    // Both are already in effect right now with the same end date (both open-ended or same boundary).
    return true;
  }
  const propFromMs = proposed.effective_from ? Date.parse(proposed.effective_from) : NaN;
  return (
    Number.isFinite(liveFromMs) &&
    Number.isFinite(propFromMs) &&
    liveFromMs === propFromMs &&
    (live.source_timezone || '') === (proposed.source_timezone || '')
  );
}

function normalizeBasisKind(kind: string | null | undefined, discountBps: number | null | undefined): string {
  if (kind === 'official_list' || (kind === 'discount_off_official' && discountBps === 10000)) {
    return 'official_list';
  }
  return kind ?? '';
}

function effectiveDiscountBps(kind: string | null | undefined, discountBps: number | null | undefined): number | null {
  if (kind === 'official_list') return 10000;
  return typeof discountBps === 'number' ? discountBps : null;
}

/**
 * BW1 (451): Exact semantic comparison between the authoritative current live
 * agreement on the server and the operator's proposed preview — NEVER compares
 * rounded display labels!
 */
export function doesLiveAgreementFulfillDraft(
  live: ProviderCurrentActiveAgreement | null | undefined,
  proposed: PreviewData | null | undefined,
): boolean {
  if (!live || !proposed || !proposed.ready_to_authorize) return false;
  if (live.account_scope_key !== proposed.account_scope_key) return false;
  if (live.scope_key !== proposed.scope_key) return false;
  if (live.currency !== proposed.currency) return false;
  if ((live.pricing_mode || '') !== (proposed.pricing_mode || '')) return false;

  const liveBasis = normalizeBasisKind(live.basis_kind, live.discount_bps);
  const propBasis = normalizeBasisKind(proposed.basis_kind, proposed.discount_bps);
  if (liveBasis !== propBasis) return false;

  if (liveBasis === 'discount_off_official' || liveBasis === 'official_list') {
    const liveBps = effectiveDiscountBps(live.basis_kind, live.discount_bps);
    const propBps = effectiveDiscountBps(proposed.basis_kind, proposed.discount_bps);
    if (liveBps == null || propBps == null || liveBps !== propBps) return false;
  } else if (liveBasis === 'fixed_net_rate' || liveBasis === 'internal_operating') {
    if (!sameOptionalBigInt(live.fixed_prompt_rate_nanos, proposed.fixed_prompt_rate_nanos)) {
      return false;
    }
    if (!sameOptionalBigInt(live.fixed_completion_rate_nanos, proposed.fixed_completion_rate_nanos)) {
      return false;
    }
  } else {
    return false;
  }

  if (!sameEffectiveWindow(live, proposed)) return false;

  if (!sameOptionalBigInt(live.monthly_minimum_spend_nanos, proposed.monthly_minimum_spend_nanos)) {
    return false;
  }
  if ((live.monthly_minimum_currency ?? null) !== (proposed.monthly_minimum_currency ?? null)) {
    return false;
  }
  if ((live.monthly_minimum_basis ?? null) !== (proposed.monthly_minimum_basis ?? null)) {
    return false;
  }

  const liveQuals = normalizeQualifiers(live.unresolved_qualifiers);
  const propQuals = normalizeQualifiers(proposed.unresolved_qualifiers);
  if (liveQuals.length !== propQuals.length) return false;
  for (let i = 0; i < liveQuals.length; i += 1) {
    if (liveQuals[i] !== propQuals[i]) return false;
  }

  return true;
}

/**
 * Convert a `ProviderProcurementTermsRecord` (from `list_terms`) into the
 * authoritative `ProviderCurrentActiveAgreement` shape when fallback lookup is needed.
 */
export function recordToCurrentActiveAgreement(
  record: ProviderProcurementTermsRecord,
): ProviderCurrentActiveAgreement {
  const pct =
    record.discount_bps != null ? Number((record.discount_bps / 100).toFixed(2)).toString() : null;
  const zhe = record.discount_bps != null ? formatBpsZheZh(record.discount_bps) : null;
  return {
    id: record.id,
    version: record.version,
    account_scope_key: record.account_scope_key,
    scope_key: record.scope_key,
    basis_kind: record.basis_kind,
    currency: record.currency,
    discount_bps: record.discount_bps,
    zhe_label_zh: zhe,
    payable_percent: pct,
    example_payable: pct,
    fixed_prompt_rate_nanos:
      record.fixed_prompt_rate != null ? String(record.fixed_prompt_rate) : null,
    fixed_completion_rate_nanos:
      record.fixed_completion_rate != null ? String(record.fixed_completion_rate) : null,
    fixed_cached_prompt_rate_nanos:
      record.fixed_cached_prompt_rate != null ? String(record.fixed_cached_prompt_rate) : null,
    fixed_prompt_per_million:
      record.fixed_prompt_rate != null ? formatNanosPerMillion(record.fixed_prompt_rate) : null,
    fixed_completion_per_million:
      record.fixed_completion_rate != null ? formatNanosPerMillion(record.fixed_completion_rate) : null,
    pricing_mode: record.pricing_mode,
    effective_from: record.effective_from,
    effective_until: record.effective_until,
    source_timezone: record.source_timezone,
    clause_text: record.clause_text,
    monthly_minimum_spend_nanos:
      record.monthly_minimum_spend_nanos != null ? String(record.monthly_minimum_spend_nanos) : null,
    monthly_minimum_currency: record.monthly_minimum_currency ?? null,
    monthly_minimum_basis: record.monthly_minimum_basis ?? null,
    unresolved_qualifiers: record.unresolved_qualifiers,
    model_scope: record.model_scope,
    created_at: record.created_at,
  };
}

export function formatBpsZheZh(bps: number): string | null {
  if (bps === 10000) return '原价';
  if (bps <= 0 || bps > 10000) return null;
  const digits = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
  if (bps % 1000 === 0) {
    const d = bps / 1000;
    if (d >= 1 && d <= 9) return `${digits[d]}折`;
  }
  if (bps % 100 === 0) {
    const tens = Math.floor(bps / 1000);
    const ones = Math.floor((bps % 1000) / 100);
    if (tens >= 1 && tens <= 9 && ones >= 1 && ones <= 9) {
      return `${digits[tens]}${digits[ones]}折`;
    }
  }
  const num = Number((bps / 1000).toFixed(2));
  return `${num} 折`;
}

function formatNanosPerMillion(nanos: number): string {
  const whole = Math.floor(nanos / 1_000_000_000);
  const frac = Math.abs(nanos % 1_000_000_000);
  if (frac === 0) return String(whole);
  const trimmed = String(frac).padStart(9, '0').replace(/0+$/, '');
  return `${whole}.${trimmed}`;
}

function currencyUnit(currency: string): string {
  return currency === 'USD' ? '$' : `${currency} `;
}

export function formatAgreementShortTerm(
  agreement: {
    basis_kind: string | null;
    currency: string;
    discount_bps: number | null;
    zhe_label_zh?: string | null;
    payable_percent?: string | null;
    fixed_prompt_per_million?: string | null;
    fixed_completion_per_million?: string | null;
  },
  locale: Locale,
  style: 'compact' | 'full' = 'full',
): string {
  const bps = effectiveDiscountBps(agreement.basis_kind, agreement.discount_bps);
  if (
    (agreement.basis_kind === 'discount_off_official' || agreement.basis_kind === 'official_list') &&
    bps != null
  ) {
    if (locale === 'zh-CN') {
      const zhe = agreement.zhe_label_zh || formatBpsZheZh(bps);
      if (bps === 10000) {
        return style === 'compact' ? '官方原价' : '官方原价';
      }
      if (zhe) {
        return style === 'compact' ? zhe : `官方价${zhe}`;
      }
      const pct = agreement.payable_percent || Number((bps / 100).toFixed(2)).toString();
      return style === 'compact' ? `${pct}%` : `官方价的 ${pct}%`;
    }
    if (bps === 10000) {
      return translateUI('Official list price', locale);
    }
    const pct = agreement.payable_percent || Number((bps / 100).toFixed(2)).toString();
    return style === 'compact'
      ? formatLocalizedMessage('{0}% of list', [pct], locale)
      : formatLocalizedMessage('{0}% of official list', [pct], locale);
  }
  if (
    agreement.fixed_prompt_per_million === '0' &&
    agreement.fixed_completion_per_million === '0'
  ) {
    return locale === 'zh-CN' ? '免上游费' : translateUI('Zero upstream fee', locale);
  }
  if (
    agreement.fixed_prompt_per_million != null &&
    agreement.fixed_completion_per_million != null
  ) {
    const unit = currencyUnit(agreement.currency);
    return `${unit}${agreement.fixed_prompt_per_million} / ${unit}${agreement.fixed_completion_per_million}`;
  }
  return translateUI('Current agreement', locale);
}

export type AgreementConflictCopy = {
  headerNotice: string;
  transitionTitle: string;
  costIllustration: string | null;
  keepButtonLabel: string;
  changeButtonLabel: string;
  fulfilledTitle: string;
};

/**
 * BW1 (450–451): Build plain, fully localized comparison copy for divergent
 * procurement-agreement conflicts and already-fulfilled states.
 */
export function buildAgreementConflictCopy(
  live: ProviderCurrentActiveAgreement,
  proposed: PreviewData | null,
  locale: Locale,
): AgreementConflictCopy {
  const liveCompact = formatAgreementShortTerm(live, locale, 'compact');
  const liveFull = formatAgreementShortTerm(live, locale, 'full');

  const headerNotice = formatLocalizedMessage(
    'Purchase agreement is now {0}. Your changes have not been saved.',
    [liveCompact],
    locale,
  );
  const keepButtonLabel = formatLocalizedMessage('Keep {0}', [liveCompact], locale);
  const fulfilledTitle = formatLocalizedMessage(
    'The current agreement is already {0}.',
    [liveFull],
    locale,
  );

  if (!proposed || !proposed.ready_to_authorize) {
    return {
      headerNotice,
      transitionTitle: formatLocalizedMessage(
        'Current agreement: {0}',
        [liveFull],
        locale,
      ),
      costIllustration: null,
      keepButtonLabel,
      changeButtonLabel: translateUI('Apply updated agreement', locale),
      fulfilledTitle,
    };
  }

  const propShape = {
    basis_kind: proposed.basis_kind,
    currency: proposed.currency,
    discount_bps: proposed.discount_bps,
    zhe_label_zh: proposed.readback?.zhe_label_zh ?? null,
    payable_percent: proposed.readback?.payable_percent ?? null,
    fixed_prompt_per_million: proposed.fixed_prompt_per_million,
    fixed_completion_per_million: proposed.fixed_completion_per_million,
  };
  const propCompact = formatAgreementShortTerm(propShape, locale, 'compact');
  const propFull = formatAgreementShortTerm(propShape, locale, 'full');

  const liveBps = effectiveDiscountBps(live.basis_kind, live.discount_bps);
  const propBps = effectiveDiscountBps(proposed.basis_kind, proposed.discount_bps);

  const transitionTitle =
    locale === 'zh-CN' && liveBps != null && propBps != null && liveCompact !== propCompact
      ? `${liveFull}改为${propCompact}`
      : formatLocalizedMessage('Change {0} to {1}', [liveFull, propFull], locale);

  let costIllustration: string | null = null;
  if (liveBps != null && propBps != null && liveBps !== propBps) {
    const unit = currencyUnit(proposed.currency || live.currency);
    const fromAmt = live.example_payable || Number((liveBps / 100).toFixed(2)).toString();
    const toAmt =
      proposed.readback?.example_payable || Number((propBps / 100).toFixed(2)).toString();
    costIllustration =
      propBps < liveBps
        ? formatLocalizedMessage(
            'For example, at {0}100 official list, purchase cost decreases from {0}{1} to {0}{2}.',
            [unit, fromAmt, toAmt],
            locale,
          )
        : formatLocalizedMessage(
            'For example, at {0}100 official list, purchase cost increases from {0}{1} to {0}{2}.',
            [unit, fromAmt, toAmt],
            locale,
          );
  } else if (
    live.fixed_prompt_per_million != null &&
    live.fixed_completion_per_million != null &&
    proposed.fixed_prompt_per_million != null &&
    proposed.fixed_completion_per_million != null &&
    live.currency === proposed.currency
  ) {
    const unit = currencyUnit(proposed.currency);
    costIllustration = formatLocalizedMessage(
      'Per 1M tokens: input {0}{1} → {0}{2}, output {0}{3} → {0}{4}.',
      [
        unit,
        live.fixed_prompt_per_million,
        proposed.fixed_prompt_per_million,
        live.fixed_completion_per_million,
        proposed.fixed_completion_per_million,
      ],
      locale,
    );
  }

  const changeButtonLabel = formatLocalizedMessage('Change to {0}', [propCompact], locale);

  return {
    headerNotice,
    transitionTitle,
    costIllustration,
    keepButtonLabel,
    changeButtonLabel,
    fulfilledTitle,
  };
}
