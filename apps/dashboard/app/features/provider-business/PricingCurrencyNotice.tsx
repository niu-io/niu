import { useEffect, useRef } from 'react';
import { Link } from 'react-router';
import { Button } from '@/components/ui/button';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale } from '@/shell/ui-locale';

export function PricingCurrencyNotice() {
  const { ready, failed, reload } = usePlatformCurrency();
  const { t } = useLocale();
  const openedSettings = useRef(false);
  useEffect(() => {
    function checkOnReturn() {
      if (!openedSettings.current) return;
      openedSettings.current = false;
      reload();
    }
    window.addEventListener('focus', checkOnReturn);
    return () => window.removeEventListener('focus', checkOnReturn);
  }, [reload]);
  if (!ready) return <p role="status">{t('Checking currency…', '正在读取计费币种…')}</p>;
  return (
    <div role="status" className="space-y-2 rounded-lg border p-3 text-sm">
      <p>
        {failed
          ? t('Could not read the billing currency.', '暂时无法读取计费币种。')
          : t(
              'You can discover models now. Set the platform billing currency once before confirming costs. Return here to continue.',
              '可先查看模型。首次确认成本前，请在新标签页设置平台计费币种，返回后继续。',
            )}
      </p>
      <div className="flex flex-wrap gap-2">
        {!failed && (
          <Button size="sm" asChild>
            <Link onClick={() => { openedSettings.current = true; }} to="/admin/settings?tab=general" target="_blank" rel="noopener noreferrer">
              {t('Set billing currency', '设置计费币种')}
            </Link>
          </Button>
        )}
        <Button type="button" size="sm" variant="outline" onClick={reload}>
          {t('Refresh currency', '刷新币种')}
        </Button>
      </div>
    </div>
  );
}
