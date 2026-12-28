import type { ServicePolicyAction, ServicePolicySettings } from '@niu-io/sdk';
import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { policyUrl, type DocumentKind, type Policies } from '@/features/policies/policies';
import { ApiRequestError, request } from '@/lib/api-client';
import { useLocale } from '@/shell/ui-locale';

const Preview = lazy(async () => ({ default: (await import('@/features/policies/article')).PolicyArticle }));
const path = '/api/v1/admin/policies';
type Field = keyof ServicePolicySettings;
type Snapshot = { data: Policies };

export function ServicePolicySetting({ token }: { token: string }) {
  const { t, isZh } = useLocale();
  const [current, setCurrent] = useState<Policies>();
  const [failed, setFailed] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [notice, setNotice] = useState('');
  useEffect(() => {
    const controller = new AbortController();
    setCurrent(undefined);
    if (refresh > 0) setNotice('');
    setFailed(false);
    void request<Snapshot>(token, path, 'GET', undefined, controller.signal).then(({ data }) => {
      if (!controller.signal.aborted) setCurrent(data);
    }).catch(() => {
      if (!controller.signal.aborted) setFailed(true);
    });
    return () => controller.abort();
  }, [token, refresh]);

  const published = current?.published_revision;
  return (
    <section aria-label={t('Service policies', '服务政策')} className="grid gap-3 rounded-[var(--radius-panel)] bg-card p-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="grid min-w-0 gap-2">
          <div className="flex flex-wrap items-center gap-2.5">
            <h2 className="text-base font-semibold">{t('Operator and policies', '运营主体与政策')}</h2>
            {current && <Badge variant="secondary">
              {!published ? t('Unpublished', '尚未发布') : published === current.revision ? t('Published', '已发布') : t('New draft', '有新草稿')}
            </Badge>}
          </div>
          {current && (
            <p className="text-sm text-muted-foreground [overflow-wrap:anywhere]">
              {isZh ? current.settings.company_name_zh : current.settings.company_name_en}
              {' · '}{published ? `${t('Public revision', '公开版本')} ${published}` : t('Visitors see sample documents.', '访客看到的是标准样稿。')}
            </p>
          )}
        </div>
        {current && <Editor current={current} token={token} saved={(next, message) => {
          setCurrent(next);
          setNotice(message);
        }} />}
      </div>
      {failed && (
        <div role="alert" className="flex flex-wrap items-center gap-2 text-sm">
          {t('Unable to load policies.', '暂时无法加载政策。')}
          <Button variant="outline" size="sm" onClick={() => setRefresh(v => v + 1)}>{t('Retry')}</Button>
        </div>
      )}
      <div className="flex flex-wrap gap-4 text-sm">
        <a className="underline underline-offset-4" href="/privacy" target="_blank" rel="noopener noreferrer">{t('Public privacy page', '公开隐私政策页')}</a>
        <a className="underline underline-offset-4" href="/terms" target="_blank" rel="noopener noreferrer">{t('Public terms page', '公开服务条款页')}</a>
      </div>
      {notice && <p role="status" className="text-sm text-muted-foreground">{notice}</p>}
    </section>
  );
}

function Editor({ token, current, saved }: {
  token: string; current: Policies; saved: (next: Policies, message: string) => void;
}) {
  const { t, isZh } = useLocale();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState(current.settings);
  const [confirmed, setConfirmed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const [view, setView] = useState<DocumentKind | 'withdraw' | 'edit'>('edit');
  const [zh, setZh] = useState(isZh);
  const header = useRef<HTMLHeadingElement>(null);
  const fields: [Field, string, number][] = [
    ['company_name_zh', t('Company name in Chinese', '公司中文名'), 160],
    ['company_name_en', t('Company name in English', '公司英文名'), 160],
    ['address', t('Business address', '运营地址'), 320],
    ['email', t('Public contact email', '公开联系邮箱'), 254],
  ];
  const links: [Field, string, number][] = [
    ['privacy_url', t('Privacy policy URL', '隐私政策链接'), 2048],
    ['terms_url', t('Terms of service URL', '服务条款链接'), 2048],
    ['support_url', t('Refunds and support URL', '退款与支持链接'), 2048],
  ];

  function select(next: typeof view) {
    setView(next);
    setError('');
    header.current?.focus();
    header.current?.scrollIntoView({ block: 'start' });
  }

  function renderInput([key, name, max]: [Field, string, number]) {
    const link = key.endsWith('_url');
    return (
      <div className="grid min-w-0 gap-2" key={key}>
        <Label htmlFor={`policy-${key}`}>{name}</Label>
        <Input
          id={`policy-${key}`}
          type={link ? 'url' : key === 'email' ? 'email' : 'text'}
          maxLength={max}
          disabled={saving}
          autoComplete="off"
          spellCheck={false}
          placeholder={link ? t('Public HTTPS URL', '公开 HTTPS 链接') : undefined}
          value={draft[key]}
          onChange={event => {
            setDraft({ ...draft, [key]: event.target.value });
            setConfirmed(false);
            setError('');
          }}
        />
      </div>
    );
  }

  async function save(action: ServicePolicyAction) {
    if (saving || (action === 'publish' && !confirmed)) return;
    const settings = action === 'withdraw' ? current.settings : Object.fromEntries(
      Object.entries(draft).map(([key, value]) => [key, value.trim()]),
    ) as ServicePolicySettings;
    if (!settings.company_name_en || !settings.company_name_zh ||
        (action === 'publish' && (!settings.address || !settings.email))) {
      setError(t('Enter both names. Publication also requires a business address and a public email.', '请填写中英文名称。发布时还须填写运营地址和公开邮箱。'));
      return;
    }
    if (links.some(([key]) => settings[key] && !policyUrl(settings[key]))) {
      setError(t('Use public HTTPS links without login credentials.', '请使用不含登录凭据的公开 HTTPS 链接。'));
      return;
    }
    setError('');
    setSaving(true);
    try {
      const { data } = await request<Snapshot>(token, path, 'PUT', {
        expected_revision: current.revision,
        edition: current.edition,
        settings,
        action,
      });
      setOpen(false);
      saved(data, action === 'draft' ? t('Draft saved privately.', '已保存为私有草稿。') :
        action === 'publish' ? t('Policies published.', '政策已发布。') : t('Policies withdrawn. Visitors see samples.', '已撤回政策，访客将看到样稿。'));
    } catch (cause) {
      setError(cause instanceof ApiRequestError && cause.status === 409
        ? t('A newer revision exists. Copy your edits, reload and review the latest version.', '已有更新版本。请复制当前改动，刷新后核对最新内容。')
        : t('Could not save. Check the names, contact email and links, then try again.', '无法保存，请核对名称、联系邮箱和链接后重试。'));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={next => {
      if (saving) return;
      if (next) {
        setDraft(current.settings);
        setView('edit');
        setConfirmed(false);
        setError('');
        setZh(isZh);
      }
      setOpen(next);
    }}>
      <DialogTrigger asChild>
        <Button variant="outline" size="sm">{t('Manage policies', '管理政策')}</Button>
      </DialogTrigger>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle ref={header} tabIndex={-1} className="scroll-mt-6">{t('Operator and policies', '运营主体与政策')}</DialogTitle>
          <DialogDescription>
            {view === 'withdraw'
              ? t('Withdraw both public documents and contact links? Visitors will see samples again. Saved settings and history will remain.', '撤回两份公开文件和联系链接？访客将重新看到样稿。已保存的设置与历史版本会保留。')
              : t('The default names are examples. Each language uses its own name in both documents. Drafts are private.', '默认名称仅为示例。两份文件均按语言使用对应名称，草稿仅管理员可见。')}
          </DialogDescription>
        </DialogHeader>
        {view === 'edit' && <>
          <div className="grid gap-4 sm:grid-cols-2">{fields.map(renderInput)}</div>
          <div className="grid gap-3">
            <h3 className="text-sm font-medium">{t('Optional links', '可选链接')}</h3>
            <p className="text-sm text-muted-foreground">
              {t('Leave the first two links empty to use the Niu standard documents. Without a refund link, customers see a notice and your contact email.',
                '前两个链接留空时使用 Niu 标准文本。未提供退款链接时，客户会看到提示和你的联系邮箱。')}
            </p>
            {links.map(renderInput)}
          </div>
          <div className="flex flex-wrap gap-2">
            <Button variant="outline" size="sm" onClick={() => select('privacy')}>{t('Preview privacy policy', '预览隐私政策')}</Button>
            <Button variant="outline" size="sm" onClick={() => select('terms')}>{t('Preview terms', '预览服务条款')}</Button>
          </div>
          <div className="flex items-start gap-2">
            <Checkbox id="approve-policies" checked={confirmed} disabled={saving} className="mt-0.5" onCheckedChange={v => setConfirmed(v === true)} />
            <Label htmlFor="approve-policies" className="text-sm leading-relaxed">
              {t('I confirm the operator, contact details, documents and links are accurate for this service and authorized for publication.',
                '我确认运营主体、联系方式、政策内容和链接与本服务实际情况相符，并获准对外发布。')}
            </Label>
          </div>
        </>}
        {(view === 'privacy' || view === 'terms') && (
          <Suspense fallback={<p role="status">{t('Loading preview…', '正在加载预览…')}</p>}>
            <div className="flex flex-wrap gap-2">
              <Button variant="outline" size="sm" onClick={() => select('edit')}>{t('Back to editing', '返回编辑')}</Button>
              <Button variant="ghost" size="sm" onClick={() => setZh(v => !v)}>{zh ? 'English' : '简体中文'}</Button>
            </div>
            <Preview data={{ ...current, settings: draft }} kind={view} zh={zh} preview />
          </Suspense>
        )}
        {error && <Alert variant="destructive"><AlertDescription>{error}</AlertDescription></Alert>}
        <DialogFooter>
          {view === 'edit' ? <>
            {current.published_revision && <Button className="sm:mr-auto" variant="ghost" disabled={saving} onClick={() => select('withdraw')}>{t('Withdraw', '撤回')}</Button>}
            <Button variant="outline" disabled={saving} onClick={() => void save('draft')}>{t('Save draft', '保存草稿')}</Button>
            <Button disabled={saving || !confirmed} onClick={() => void save('publish')}>{t('Publish policies', '发布政策')}</Button>
          </> : <>
            <Button variant="outline" disabled={saving} onClick={() => select('edit')}>{t('Back to editing', '返回编辑')}</Button>
            {view === 'withdraw' && <Button disabled={saving} variant="destructive" onClick={() => void save('withdraw')}>{t('Confirm withdrawal', '确认撤回')}</Button>}
          </>}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
