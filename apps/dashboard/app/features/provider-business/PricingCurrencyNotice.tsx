import { useEffect, useRef } from 'react';
import { Link } from 'react-router';
import { IconLoader2 } from '@tabler/icons-react';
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
  if (!ready) {
    return (
      <div role="status" className="flex items-center gap-2 rounded-lg border p-3 text-sm text-muted-foreground">
        <IconLoader2 size={14} className="animate-spin" aria-hidden="true" />
        <span>{t('Checking billing currency…', '正在读取计费币种…')}</span>
      </div>
    );
  }
  return (
    <div role="status" className="space-y-2 rounded-lg border p-3 text-sm">
      <p>
        {failed
          ? t('Could not read the billing currency. Check settings or retry.', '暂时无法读取计费币种，请检查设置或重试。')
          : t(
              'Set the platform billing currency once (in a new tab) before confirming costs, then return here.',
              '首次确认成本前，请在新标签页设置平台计费币种，返回后继续。',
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
