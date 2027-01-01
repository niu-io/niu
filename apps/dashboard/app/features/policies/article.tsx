import { Alert, AlertDescription } from '@/components/ui/alert';
import { captureNotice, privacyPolicy, serviceTerms } from './documents';
import { policyUrl, type DocumentKind, type Policies } from './policies';

type ArticleProps = { data: Policies; kind: DocumentKind; zh: boolean; preview?: boolean };

export function PolicyArticle({ data, kind, zh, preview = false }: ArticleProps) {
  const { settings, published_revision: live, edition, updated_at: date } = data;
  const t = (en: string, cn: string) => zh ? cn : en;
  const company = zh ? settings.company_name_zh : settings.company_name_en;
  const privacy = kind === 'privacy';
  const external = policyUrl(privacy ? settings.privacy_url : settings.terms_url);
  const support = policyUrl(settings.support_url);
  const sections = privacy ? privacyPolicy(company, zh) : serviceTerms(company, zh);
  const title = privacy ? t('Privacy policy', '隐私政策') : t('Terms of service', '服务条款');
  return (
    <article lang={zh ? 'zh-CN' : 'en'} className="grid min-w-0 gap-7 [overflow-wrap:anywhere] print:block">
      <header className="grid gap-3">
        <p className="text-sm font-medium text-muted-foreground">
          {company} · {t('Edition', '标准版')} {edition}
          {!preview && live && date && <> · {t('Revision', '修订号')} {live} · {t('Published', '发布于')} <time dateTime={date}>{new Date(date).toLocaleDateString(zh ? 'zh-CN' : 'en', { dateStyle: 'medium', timeZone: 'UTC' })}</time></>}
        </p>
        <h1 className="text-3xl font-semibold tracking-tight">{title}</h1>
        {preview ? (
          <p className="text-sm font-medium">{t('Private preview for administrators.', '草稿预览，仅管理员可见。')}</p>
        ) : !live && (
          <Alert role="status"><AlertDescription>
            {t('This Niu sample is not in effect. The operator name is an example and contact details are unconfirmed. Check with the organization hosting this service before use or payment.', '这是 Niu 标准样稿，尚未生效。名称为示例，运营主体和联系方式待确认。使用或付款前，请联系部署此服务的组织。')}
          </AlertDescription></Alert>
        )}
        {external && (
          <Alert role="status">
            <AlertDescription>
              {t('The operator selected an external document. The standard text below is for reference only.', '运营方选用了外部文件。下方标准文本仅供参考。')}
              {' '}<a href={external} target="_blank" rel="noopener noreferrer" className="underline underline-offset-4">
                {t('Read the operator’s document', '打开运营方文件')} ({new URL(external).hostname})
              </a>
            </AlertDescription>
          </Alert>
        )}
      </header>
      {sections.map(([heading, ...paragraphs], index) => (
        <section key={heading} className="grid gap-2 print:mt-4 print:break-inside-avoid">
          <h2 className="text-lg font-semibold tracking-tight">{index + 1}. {heading}</h2>
          {paragraphs.map((paragraph, i) => (
            <p key={paragraph} className={!privacy && (index === 2 || index === 3) && i === 0 ? 'font-medium leading-7' : 'leading-7'}>
              {paragraph}
            </p>
          ))}
          {privacy && index === 2 && (
            <aside className="mt-1 grid gap-1 rounded-lg bg-muted p-4 text-sm leading-relaxed">
              <strong>{t('Current activity log setting', '当前活动日志设置')}</strong>
              <p>{captureNotice(data.payload_capture, zh)}</p>
            </aside>
          )}
        </section>
      ))}
      <section className="grid gap-2 rounded-[var(--radius-panel)] bg-card p-5 print:mt-4 print:break-inside-avoid">
        <h2 className="text-lg font-semibold">{t('Contact the operator', '联系运营方')}</h2>
        <address className="grid gap-1 not-italic">
          <strong>{company}</strong>
          {settings.address && <span>{settings.address}</span>}
          {settings.email ?
            <a href={`mailto:${encodeURIComponent(settings.email).replace('%40', '@')}`} className="w-fit max-w-full underline underline-offset-4">{settings.email}</a>
            : <span>{t('The operator has not supplied a contact address.', '运营方尚未提供联系邮箱。')}</span>}
        </address>
        {support ?
          <a className="underline underline-offset-4" target="_blank" rel="noopener noreferrer" href={support}>
            {t('Refunds and support', '退款与支持')}
          </a> :
          <p className="text-sm text-muted-foreground">{t('No dedicated refund link is available. Confirm refund arrangements before paying.', '运营方尚未提供专用退款链接。付款前请确认退款安排。')}</p>}
      </section>
    </article>
  );
}
