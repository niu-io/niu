import { useLocation } from 'react-router';
import { IconChevronDown, IconLanguage, IconPrinter } from '@tabler/icons-react';
import NiuBrand from '@/components/NiuBrand';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { useLocale, type Locale } from '@/shell/locale';
import { PolicyArticle } from './article';
import { usePublicPolicies } from './policies';

export default function PolicyPage() {
  const { t, isZh, locale, setLocale } = useLocale();
  const privacy = useLocation().pathname.replace(/\/+$/, '') === '/privacy';
  const data = usePublicPolicies();
  return (
    <main className="mx-auto grid w-full max-w-3xl gap-9 px-5 pb-14 sm:px-8">
      <title>{privacy ? t('Privacy policy · Niu', '隐私政策 · 牛元') : t('Terms of service · Niu', '服务条款 · 牛元')}</title>
      <header className="flex items-center justify-between gap-2 border-b py-4 print:hidden">
        <a href="/models" aria-label={t('Niu models', 'Niu 模型')}><NiuBrand locale={locale} className="w-20" /></a>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="sm" aria-label={t('Language', '语言')}>
              <IconLanguage aria-hidden="true" />{isZh ? '简体中文' : 'English'}<IconChevronDown aria-hidden="true" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuRadioGroup value={locale} onValueChange={value => setLocale(value as Locale)}>
              <DropdownMenuRadioItem value="en">English</DropdownMenuRadioItem>
              <DropdownMenuRadioItem value="zh-CN">简体中文</DropdownMenuRadioItem>
            </DropdownMenuRadioGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      </header>
      {data === undefined ? <p role="status">{t('Loading document…', '正在加载文件…')}</p> : data === null ? (
        <Alert variant="destructive">
          <AlertDescription>
            {t('Could not verify the current document. Please try again before continuing.', '暂时无法核实当前文件，请稍后重试。')}
            <Button variant="outline" size="sm" onClick={() => window.location.reload()}>{t('Retry', '重试')}</Button>
          </AlertDescription>
        </Alert>
      ) : <PolicyArticle kind={privacy ? 'privacy' : 'terms'} data={data} zh={isZh} />}
      <footer className="flex flex-wrap items-center justify-between gap-4 border-t pt-5 text-sm print:hidden">
        {data && <Button variant="outline" size="sm" onClick={() => window.print()}>
          <IconPrinter aria-hidden="true" />{t('Print', '打印')}
        </Button>}
        <a className="underline underline-offset-4" href={privacy ? '/terms' : '/privacy'}>
          {privacy ? t('Terms of service', '服务条款') : t('Privacy policy', '隐私政策')}
        </a>
        <a className="underline underline-offset-4" href="/pricing">{t('Pricing', '价格')}</a>
      </footer>
    </main>
  );
}
