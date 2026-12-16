import { Link } from 'react-router';
import { Button } from '@/components/ui/button';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useLocale } from '@/shell/ui-locale';

export function PricingCurrencyNotice() {
  const { ready, failed, reload } = usePlatformCurrency();
  const { t } = useLocale();
  if (!ready) return <p role="status">{t('Checking currency…', '正在读取计费币种…')}</p>;
  return (
    <div role="status" className="space-y-2 rounded-lg border p-3 text-sm">
      <p>
        {failed
          ? t('Could not read the billing currency.', '暂时无法读取计费币种。')
          : t(
              'Set the platform currency in a new tab, then return and refresh the currency here.',
              '请先在新标签页设置平台计费币种，再回到这里刷新币种。',
            )}
      </p>
      <div className="flex flex-wrap gap-2">
        {!failed && (
          <Button size="sm" asChild>
            <Link to="/admin/settings?tab=general" target="_blank" rel="noopener noreferrer">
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
