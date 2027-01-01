import { useEffect, useState } from 'react';
import { request } from '@/lib/api-client';
import { formatExactUnitAtoms, money } from '@/lib/money';
import { useLocale } from '@/shell/ui-locale';
import { usePlatformCurrency } from '@/shell/platform-currency';

type CashLimits = {
  currency: string;
  limit_nanos: string | null;
  committed_nanos: string;
  monthly_limit_nanos: string | null;
  monthly_committed_nanos: string;
  monthly_timezone: string;
};

type CreditLimit = {
  unit: { name: string; display_precision: number } | null;
  limit_atoms: string | null;
  committed_atoms: string;
  credits_admission_blocked_by_monetary_limit: boolean;
};

type Limits = {
  cash: CashLimits | null;
  credit: CreditLimit | null;
};

const exact = (value: unknown): value is string => typeof value === 'string' && /^\d{1,64}$/.test(value);

// Data belongs to this one grant, payer and currency. Never show the previous
// workspace's spending terms while the new selection is still loading.
export function useSpendingReview(token: string, scope: string, workspace: string | undefined, retry: number) {
  const { currency, billingMode, ready, failed } = usePlatformCurrency();
  const credits = billingMode === 'credits';
  const key = JSON.stringify([scope, workspace, currency, billingMode, retry]);
  const [state, setState] = useState<{ key: string; limits: Limits | null }>();
  useEffect(() => {
    if (!workspace || !scope || !currency || !ready || failed) return;
    const controller = new AbortController();
    const { signal } = controller;
    const path = `/api/v1/workspaces/${encodeURIComponent(workspace)}`;
    void Promise.all([
      request<{ data: CashLimits | null }>(token, `${path}/spending-limit/${encodeURIComponent(currency)}`, 'GET', undefined, signal),
      credits ? request<{ data: CreditLimit }>(token, `${path}/units/limit`, 'GET', undefined, signal) : null,
    ]).then(([limit, units]) => {
      if (signal.aborted) return;
      const cash = limit.data;
      const credit = units?.data ?? null;
      if (cash !== null && (cash.currency !== currency ||
          (cash.limit_nanos !== null && (!exact(cash.limit_nanos) || !exact(cash.committed_nanos))) ||
          (cash.monthly_limit_nanos !== null && (!exact(cash.monthly_limit_nanos) || !exact(cash.monthly_committed_nanos))))) {
        throw new Error('Invalid workspace limits');
      }
      if (credits && (!credit?.unit?.name || !exact(credit.committed_atoms) ||
          (credit.limit_atoms !== null && !exact(credit.limit_atoms)))) throw new Error('Invalid credit limit');
      setState({ key, limits: { cash, credit } });
    }).catch(() => {
      if (!signal.aborted) setState({ key, limits: null });
    });
    return () => controller.abort();
  }, [key, token, workspace, scope, currency, credits, ready, failed]);
  if (failed || (ready && !currency)) return null;
  return state?.key === key ? state.limits : undefined;
}

export function SpendingReview({ payer, limits, duration, protocols, models }: {
  payer: string; limits: Limits; duration: string; protocols: string; models: string[] | null;
}) {
  const { t } = useLocale();
  const { cash, credit } = limits;
  const total = cash?.limit_nanos;
  const monthly = cash?.monthly_limit_nanos;
  const formatCredit = (atoms: string) => formatExactUnitAtoms(atoms, credit?.unit?.name ?? '', credit?.unit?.display_precision);
  return (
    <section className="grid gap-2 rounded-lg border border-border bg-card p-4 text-sm leading-relaxed [overflow-wrap:anywhere]" aria-label={t('Spending authorization', '费用授权')}>
      <h3 className="font-semibold">{t('Who pays', '付款方')} · {payer}</h3>
      <p>{t('Billable calls use this organization’s account. Direct provider keys bill their owner separately.',
        '付费调用由此组织账户结算。使用自有上游密钥时，费用由密钥所有者另行承担。')}</p>
      <dl className="grid gap-1 text-xs tabular-nums text-muted-foreground">
        {credit?.unit && <div className="flex flex-wrap justify-between gap-1">
          <dt>{t('Workspace credits', '工作空间积分限额')}</dt>
          <dd>{credit.limit_atoms === null ? t('No credit limit set', '未设置积分限额')
            : `${formatCredit(credit.committed_atoms)} / ${formatCredit(credit.limit_atoms)}`}</dd>
        </div>}
        {cash && total != null && <div className="flex flex-wrap justify-between gap-1">
          <dt>{t('Workspace committed / total limit', '工作空间已占用 / 总限额')}</dt>
          <dd>{cash.currency} {money(cash.committed_nanos, cash.currency)} / {money(total, cash.currency)}</dd>
        </div>}
        {cash && monthly != null && <div className="flex flex-wrap justify-between gap-1">
          <dt>{t('Monthly committed / limit', '本月已占用 / 月限额')} ({cash.monthly_timezone})</dt>
          <dd>{cash.currency} {money(cash.monthly_committed_nanos, cash.currency)} / {money(monthly, cash.currency)}</dd>
        </div>}
        {total == null && monthly == null && !credit && <div><dt>{t('No workspace spending limit set', '未设置工作空间消费限额')}</dt></div>}
        <div className="flex flex-wrap justify-between gap-1"><dt>{t('Duration', '有效期')}</dt><dd>{duration}</dd></div>
        <div>
          <dt className="inline">{t('Models', '模型')} · </dt>
          <dd className="inline">
            {models === null ? t('All current and future workspace models', '工作空间现有及今后新增的全部模型')
              : models.length > 0 ? models.join(' · ') : t('Choose at least one model', '请至少选择一个模型')}
          </dd>
        </div>
        <div><dt className="inline">{t('Interfaces', '接口')} · </dt><dd className="inline">{protocols}</dd></div>
      </dl>
      <p className="font-medium">{t('This agent gets no separate spending cap. Final usage may exceed the initial hold.',
        '此 Agent 没有单独的消费上限。最终费用可能超过初始预留。')}</p>
      {models === null && <p className="font-medium">{t('This also allows newly added models at their applicable prices.', '今后新增的模型也在授权范围内，按适用价格计费。')}</p>}
      {credit?.credits_admission_blocked_by_monetary_limit && <p>{t('An existing currency limit blocks spending credits.', '现有货币限额会阻止积分消费。')}</p>}
    </section>
  );
}
