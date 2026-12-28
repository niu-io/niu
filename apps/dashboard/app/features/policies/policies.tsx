import type { ServicePolicyConfiguration } from '@niu-io/sdk';
import { useEffect, useState } from 'react';
import { useLocale } from '@/shell/locale';

export type Policies = ServicePolicyConfiguration['data'];
export type DocumentKind = 'privacy' | 'terms';

export function usePublicPolicies() {
  const [state, setState] = useState<Policies | null | undefined>(undefined);
  useEffect(() => {
    let controller: AbortController | undefined;
    async function load() {
      controller?.abort();
      controller = new AbortController();
      const { signal } = controller;
      try {
        const res = await fetch('/api/v1/public/policies', {
          cache: 'no-store', credentials: 'omit', redirect: 'error', signal,
        });
        const data: Policies | null = res.ok ? (await res.json()).data : null;
        if (!signal.aborted) setState(data?.settings ? data : null);
      } catch {
        if (!signal.aborted) setState(null);
      }
    }
    void load();
    const refresh = () => {
      if (document.visibilityState === 'visible') void load();
    };
    document.addEventListener('visibilitychange', refresh);
    return () => {
      controller?.abort();
      document.removeEventListener('visibilitychange', refresh);
    };
  }, []);
  return state;
}

export function policyUrl(value?: string) {
  if (!value?.startsWith('https://') || /[\\\s]/.test(value) || value[8] === '/' || value.slice(8).split(/[/?#]/, 1)[0].includes('@')) return '';
  try {
    const url = new URL(value);
    return url.username || url.password ? '' : url.href;
  } catch {
    return '';
  }
}

export function PolicyLinks({ funding = false }: { funding?: boolean }) {
  const { t } = useLocale();
  const data = usePublicPolicies();
  const live = data?.published_revision ? data.settings : null;
  const support = policyUrl(live?.support_url);
  return (
    <div className="grid min-w-0 gap-1 text-xs leading-relaxed text-muted-foreground [overflow-wrap:anywhere]">
      <nav className="flex flex-wrap gap-x-4 gap-y-1" aria-label={t('Policies and support', '政策与支持')}>
        <a className="underline underline-offset-4" target="_blank" rel="noopener noreferrer" href={policyUrl(live?.privacy_url) || '/privacy'}>
          {t('Privacy policy', '隐私政策')}
        </a>
        <a className="underline underline-offset-4" target="_blank" rel="noopener noreferrer" href={policyUrl(live?.terms_url) || '/terms'}>
          {t('Terms of service', '服务条款')}
        </a>
        {support && <a className="underline underline-offset-4" target="_blank" rel="noopener noreferrer" href={support}>
          {t('Refunds and support', '退款与支持')}
        </a>}
      </nav>
      {data === null && <p role="alert">{t('Policy status is unavailable. Check with the operator before continuing.', '暂时无法核实政策状态，请先向运营方确认。')}</p>}
      {data && !live && <p>{t('Sample documents. The operator has not published its policies yet.', '当前为标准样稿，运营方尚未发布正式政策。')}</p>}
      {(funding || live) && data && !support && <p>
        {funding ? t('No refund link has been provided. Confirm refund arrangements before paying.', '运营方尚未提供退款链接，请在付款前确认退款安排。') :
          t('No refund link has been provided. Contact the operator for support.', '运营方尚未提供退款链接。如需协助，请联系运营方。')}
        {live?.email && <> <a className="underline" href={`mailto:${live.email}`}>{live.email}</a></>}
      </p>}
    </div>
  );
}
