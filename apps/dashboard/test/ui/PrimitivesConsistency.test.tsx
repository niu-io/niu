import { formatExactNanos } from '@/features/providers/use-probe-budget';
import { customerRate, isFreeTariff } from '@/features/models/customer-rates';
import { privacyPolicy, serviceTerms } from '@/features/policies/documents';
import { policyUrl } from '@/features/policies/policies';
import { tokenBand } from '@/features/retail-pricing/text-terms';
import { workspaceKeyDetailPath, workspaceKeyPagePath } from '@/features/keys/api';
import * as apiClient from '@/lib/api-client';
import { prefetchRouteData } from '@/shell/prefetch';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { render } from '@testing-library/react';
import PageHeader, { PageHeaderTabsTargetContext } from '@/components/PageHeader';
import { Avatar, AvatarFallback } from '@/components/ui/avatar';
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from '@/components/ui/empty';
import { Label } from '@/components/ui/label';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';

function collectTsxFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectTsxFiles(full));
    } else if (entry.name.endsWith('.tsx')) {
      results.push(full);
    }
  }
  return results;
}

describe('Shared UI primitives layout safeguards', () => {
  it('keeps paid verification receipts precise down to one nanounit', () => {
    expect(formatExactNanos(1)).toBe('0.000000001');
    expect(formatExactNanos(17_070)).toBe('0.00001707');
    expect(formatExactNanos(2_000_000)).toBe('0.002');
    expect(formatExactNanos(0)).toBe('0');
  });

  it('excludes a collapsed off-canvas sidebar from keyboard traversal', () => {
    const sidebar = readFileSync(resolve(process.cwd(), 'app/components/ui/sidebar.tsx'), 'utf8');
    expect(sidebar).toContain('inert={state === "collapsed" && collapsible === "offcanvas" || undefined}');
  });

  it('keeps a single provider pricing flow without static browser price snapshots', () => {
    const files = readdirSync(resolve('app/features/provider-business'));
    for (const obsolete of ['ProviderModels.tsx', 'ProviderModelsTable.tsx', 'BatchOfficialPricingDialog.tsx', 'ModelDiscountDialog.tsx', 'official-reference-prices.ts']) {
      expect(files).not.toContain(obsolete);
    }
  });

  const appDir = resolve(process.cwd(), 'app');
  it('gives expanded promotion quotes a full row in the dialog', () => {
    const source = readFileSync(join(appDir, 'features/retail-pricing/promotions.tsx'), 'utf8');
    const css = readFileSync(join(appDir, 'styles/surfaces.css'), 'utf8');
    expect(source).toContain('className="promotion-states"');
    expect(source).toContain('aria-expanded={terms === item.row.revision}');
    expect(source).toContain('<MediaPromotionChanges original={selected.original_schedule} result={selected.schedule}');
    expect(source).toContain('<ScheduleRevision prior={selected.original_schedule} schedule={selected.schedule}');
    expect(css).toContain('.promotion-states > tbody > tr > td:not([data-label]) { grid-column: 1 / -1; }');
  });

  const tsxFiles = collectTsxFiles(appDir);

  it('pins both credit tariff writes to the revision shown on opening', () => {
    const source = readFileSync(join(appDir, 'features/retail-pricing/unit-tariffs.tsx'), 'utf8');
    expect(source.match(/const \[config\] = useState\(openingConfig\)/g)).toHaveLength(2);
    expect(source.match(/expected_revision: config\.revision/g)).toHaveLength(2);
    expect(source).not.toContain('expected_revision: latestCfg');
  });

  it('keeps storage precision guidance out of the credit tariff heading', () => {
    const source = readFileSync(join(appDir, 'features/retail-pricing/unit-tariffs.tsx'), 'utf8');
    expect(source).not.toContain('decimal places are stored exactly');
  });

  it('keeps per-workspace charge headers and values visible on phones', () => {
    const source = readFileSync(join(appDir, 'features/activity/global-page.tsx'), 'utf8');
    const section = source.split('<section aria-label={uiT("Activity by workspace")}')[1].split('</section>')[0];
    for (const tag of ['TableHead', 'TableCell']) {
      const cells = [...section.matchAll(new RegExp(`<${tag}\\b([^>]*)>`, 'g'))];
      expect(cells.at(-1)?.[1]).toContain('whitespace-normal');
      expect(cells.at(-1)?.[1]).not.toContain('hidden');
    }
  });

  it('keeps Empty placeholders card-free, spacious, and auto-centered on full-page routes', () => {
    const { container } = render(
      <Empty>
        <EmptyHeader>
          <EmptyMedia variant="icon" />
          <EmptyTitle>尚未配置工作空间护栏策略</EmptyTitle>
          <EmptyDescription>为当前工作空间的所有 API 密钥统一配置模型限制、内容过滤及外部检测规则。</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>Actions</EmptyContent>
      </Empty>,
    );
    const root = container.querySelector('[data-slot="empty"]') as HTMLElement;
    const header = container.querySelector('[data-slot="empty-header"]') as HTMLElement;
    const title = container.querySelector('[data-slot="empty-title"]') as HTMLElement;
    const desc = container.querySelector('[data-slot="empty-description"]') as HTMLElement;
    const content = container.querySelector('[data-slot="empty-content"]') as HTMLElement;
    expect(root).toBeTruthy();
    expect(root.className).not.toContain('bg-card');
    expect(root.className).not.toContain('radius-panel');
    expect(root.className).toContain('w-full');
    expect(root.className).toContain('gap-5');
    expect(header.className).toContain('max-w-xl');
    expect(title.className).toContain('text-base');
    expect(title.className).toContain('leading-snug');
    expect(desc.className).toContain('max-w-[36rem]');
    expect(desc.className).toContain('leading-relaxed');
    expect(desc.className).toContain('text-balance');
    expect(content.className).toContain('max-w-xl');
    expect(content.className).not.toContain('max-w-sm');
    const surfaces = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
    expect(surfaces).toContain('.page-content > .gateway-route-content > div > :has(> [data-slot="empty"])');
    expect(surfaces).not.toContain('.guardrails-page:has(> .guardrails-empty) { display: flex; flex: 0 0 auto;');
    const guardrails = readFileSync(join(appDir, 'features/guardrails/page.tsx'), 'utf8');
    expect(guardrails).toContain('guardrails-page empty-region');
    const assets = readFileSync(join(appDir, 'features/assets/page.tsx'), 'utf8');
    expect(assets).not.toContain('<div className="space-y-5">');
    const library = readFileSync(join(appDir, 'features/library/page.tsx'), 'utf8');
    expect(library).not.toContain('min-h-64');
    expect(guardrails).not.toContain('min-h-[min(56dvh,28rem)]');
  });

  it('forbids card-styled Empty overrides across the entire dashboard app', () => {
    const violations: string[] = [];
    const pattern = /<Empty\b[^>]*(?:bg-card|bg-muted|rounded-xl|rounded-2xl|radius-panel|shadow)/g;
    for (const file of tsxFiles) {
      const source = readFileSync(file, 'utf8');
      for (const match of source.matchAll(pattern)) {
        const line = source.slice(0, match.index ?? 0).split('\n').length;
        violations.push(`${relative(appDir, file)}:${line}`);
      }
    }
    expect(violations).toEqual([]);
  });

  it('uses CJK-safe line height on Label instead of leading-none', () => {
    const { container } = render(<Label htmlFor="field">模型访问权限</Label>);
    const label = container.querySelector('[data-slot="label"]') as HTMLElement;
    expect(label).toBeTruthy();
    expect(label.className).not.toContain('leading-none');
    expect(label.className).toContain('leading-snug');
  });

  it('forbids leading-none overrides on Label across the entire dashboard app', () => {
    const violations: string[] = [];
    const pattern = /<Label\b[^>]*leading-none/g;
    for (const file of tsxFiles) {
      const source = readFileSync(file, 'utf8');
      for (const match of source.matchAll(pattern)) {
        const line = source.slice(0, match.index ?? 0).split('\n').length;
        violations.push(`${relative(appDir, file)}:${line}`);
      }
    }
    expect(violations).toEqual([]);
  });

  it('withholds both adjacent previews for unsupported token counts', () => {
    const overflow = '9223372036854775808';
    expect(tokenBand('33', overflow)).toBe('—');
    expect(tokenBand(overflow)).toBe('—');
    expect(tokenBand('33', '43')).toBe('33–42');
  });

  it('uses the same tier boundary validation for the editor field and submitted schedule', () => {
    const field = readFileSync(join(appDir, 'features/retail-pricing/text-rate-band.tsx'), 'utf8');
    const schedule = readFileSync(join(appDir, 'features/retail-pricing/text-terms.ts'), 'utf8');
    expect(field).toContain('input?.setCustomValidity(validStart ?');
    expect(field).toContain('const range = validStart ? tokenBand(');
    expect(schedule).toContain('if (!validTierThreshold(tier.minimum_input_tokens');
  });

  it('retains the global zero-specificity field-spacing safeguard in foundation.css', () => {
    const css = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(css).toContain(':has(> [data-slot="label"]:not(.sr-only))');
    expect(css).toContain('gap: 0.5rem');
  });

  it('keeps the Models catalog as a spacious responsive multi-column card grid instead of cramped cards or a single-column stack', () => {
    const css = readFileSync(resolve(process.cwd(), 'app/features/models/models.css'), 'utf8');
    const block = css.match(/\.models-cards\s*\{[^}]*\}/)?.[0] ?? '';
    expect(block).toContain('display: grid');
    expect(block).toMatch(/grid-template-columns:\s*repeat\(auto-fill,\s*minmax\(/);
    const minPxMatch = block.match(/(\d+)px/);
    expect(Number(minPxMatch?.[1] ?? 0)).toBeGreaterThanOrEqual(340);
    expect(block).not.toContain('flex-direction: column');
    const skeletons = readFileSync(join(appDir, 'components/PageSkeletons.tsx'), 'utf8');
    expect(skeletons).toContain('minmax(min(100%,352px),1fr)');
  });

  it('keeps the developer mark, wrapping title and exact model ID together on catalog cards', () => {
    const table = readFileSync(join(appDir, 'features/models/components/ModelTable.tsx'), 'utf8');
    const css = readFileSync(join(appDir, 'features/models/models.css'), 'utf8');
    const header = table.slice(table.indexOf('className="models-card-header"'), table.indexOf('className="models-card-modalities"'));
    expect(header).toContain('<ProviderLogo provider={modelIdentity(model)}');
    expect(header).toContain('<h2>');
    expect(header).toContain('className="models-card-version"');
    expect(header).toContain('<code className="models-card-id">{model.id}</code>');
    expect(table.match(/className="models-card-id"/g)).toHaveLength(1);
    expect(css).toMatch(/\.models-card-identity\s*\{[^}]*overflow-wrap:\s*anywhere/);
    expect(css).not.toMatch(/\.models-card-(?:identity|title|id)\s*\{[^}]*text-overflow:\s*ellipsis/);
  });

  it('uses distinct brand-tinted fallback surface tokens on AvatarFallback instead of bg-muted', () => {
    const { container } = render(
      <Avatar>
        <AvatarFallback>D</AvatarFallback>
      </Avatar>,
    );
    const fallback = container.querySelector('[data-slot="avatar-fallback"]') as HTMLElement;
    expect(fallback).toBeTruthy();
    expect(fallback.className).toContain('--avatar-brand-bg');
    expect(fallback.className).toContain('--avatar-brand-fg');
    expect(fallback.className).not.toContain('bg-muted');
  });

  it('sizes the narrow log date control to its selected range', () => {
    const css = readFileSync(join(appDir, 'styles/operations.css'), 'utf8');
    expect(css).not.toMatch(/\.request-date-trigger\s*\{\s*width:\s*100px;/);
  });

  it('reserves room for the current breadcrumb in narrow headers', () => {
    const css = readFileSync(join(appDir, 'styles/surfaces.css'), 'utf8');
    expect(css).toContain('[data-slot="breadcrumb-item"]:last-child { flex: 1 0 auto;');
    expect(css).toContain('[data-slot="breadcrumb-item"]:only-child { max-width: 100%; }');
    expect(css).toContain('[data-slot="breadcrumb-separator"].hidden + [data-slot="breadcrumb-item"]:last-child { max-width: 100%; }');
  });

  it('preserves the workspace picker and section link in nested phone headers', () => {
    const shell = readFileSync(join(appDir, 'shell/ShellHeader.tsx'), 'utf8');
    const css = readFileSync(join(appDir, 'styles/surfaces.css'), 'utf8');
    expect(shell).toContain('<BreadcrumbList data-workspace-trail');
    expect(css).toContain('[data-workspace-trail]:has(> :nth-child(5))');
    expect(css).toContain('> :first-child > a, > :nth-child(2) { display: none; }');
  });

  it('keeps event setup methods in their action labels', () => {
    const events = readFileSync(join(appDir, 'features/event-subscriptions/page.tsx'), 'utf8');
    expect(events).not.toContain('You can use your coding agent or follow the API reference.');
  });

  it('keeps the customer creation label visible on phones', () => {
    const customers = readFileSync(join(appDir, 'features/customers/customer-directory.tsx'), 'utf8');
    expect(customers).not.toMatch(/className="hidden sm:inline">\{uiT\("New customer"\)/);
  });

  it('offers recovery when an audit category or search yields no matches', () => {
    const source = readFileSync(join(appDir, 'features/audit-logs/page.tsx'), 'utf8');
    expect(source).toContain("const filtered = category !== 'all' || Boolean(query.trim())");
    expect(source).toContain('filtered && <EmptyContent>');
    expect(source).toContain('searchInput.current?.focus()');
  });

  it('limits speculative key reads to the directory loader’s first page', () => {
    const workspace = { id: 'team', slug: 'team', name: 'Team', organization_id: 'org', organization_name: 'Org' };
    const session = {
      token: 'session', authorityKey: 'scope', principalKey: 'member', session: null,
      activeWorkspace: workspace, workspaces: [workspace], organizations: [],
    };
    const prefetch = vi.spyOn(apiClient, 'prefetchGet').mockImplementation(() => {});
    try {
      for (const path of ['/activity', '/generations', '/workspaces/team/usage', '/workspaces/team/executions', '/workspaces/team/keys/agent']) {
        prefetchRouteData(path, '', session);
      }
      const keyReads = () => prefetch.mock.calls.map(([, path]) => path).filter(path => /\/keys(?:[/?]|$)/.test(path));
      expect(keyReads()).toEqual([]);
      prefetchRouteData('/workspaces/team/keys', '', session);
      expect(keyReads()).toEqual(['/api/v1/workspaces/team/keys?limit=50']);
      expect(workspaceKeyPagePath('team', 'inactive', 'next')).toBe('/api/v1/workspaces/team/keys?limit=50&status=inactive&after=next');
    } finally {
      prefetch.mockRestore();
    }
  });

  it('resolves a key detail without fetching the directory or leaking path syntax', () => {
    expect(workspaceKeyDetailPath('team', 'agent-2')).toBe('/api/v1/workspaces/team/keys/lookup/agent-2');
    for (const value of ['', '..', 'a/b', 'agent?reveal=true', 'a#b', 'a'.repeat(49)]) {
      expect(workspaceKeyDetailPath('team', value)).toBeNull();
    }
    const route = readFileSync(join(appDir, 'features/keys/detail-page.tsx'), 'utf8');
    const detail = readFileSync(join(appDir, 'features/keys/components/KeyDetailView.tsx'), 'utf8');
    expect(route).toContain('workspaceKeyDetailPath(workspace.id, params.keyId');
    expect(route).toContain('loaderSnapshot.endpoint === endpoint');
    expect(detail).toContain('cachedKeyGet<WorkspaceKeyLookup>(token, detailPath');
    expect(detail).not.toMatch(/(?:cachedKeyGet|peekCachedKeyGet).*\(token, collectionPath/);
    expect(detail).not.toContain('setRevealedSecret(result.token)');
  });

  it('keeps the key directory as a responsive list instead of a fixed-width table', () => {
    const css = readFileSync(resolve(process.cwd(), 'app/styles/operations.css'), 'utf8');
    const keys = readFileSync(join(appDir, 'features/keys/components/KeysView.tsx'), 'utf8');
    expect(keys).not.toMatch(/className="header-icon-action"[^>]+aria-label=\{uiT\("New key"\)/);
    expect(css).toContain('.key-rows {');
    expect(css).toContain('.key-row-facts {');
    expect(css).toContain('@media (max-width: 900px)');
    expect(css).not.toContain('.key-table');
    expect(keys).toContain('<ul className="key-rows">');
    expect(keys).not.toContain('key-table');
  });

  it('caps bar width across every Recharts Bar in the dashboard so single-bucket data never fills the canvas', () => {
    const violations: string[] = [];
    const pattern = /<Bar\b[^>]*>/g;
    for (const file of tsxFiles) {
      const source = readFileSync(file, 'utf8');
      for (const match of source.matchAll(pattern)) {
        if (!/maxBarSize=/.test(match[0])) {
          const line = source.slice(0, match.index ?? 0).split('\n').length;
          violations.push(`${relative(appDir, file)}:${line}`);
        }
      }
    }
    expect(violations).toEqual([]);
  });

  it('keeps account activity reachable on both global activity tabs', () => {
    const rail = readFileSync(join(appDir, 'shell/ShellNavigation.tsx'), 'utf8');
    expect(rail).toContain('<ProductRailLink to="/activity"');
    expect(rail).toContain("isActive={pathname === '/activity' || pathname.startsWith('/activity/')}");
  });

  it('portals top-level PageHeader tabs into #dashboard-page-tabs and falls back inline when nested', () => {
    const host = document.createElement('div');
    host.id = 'dashboard-page-tabs';
    document.body.appendChild(host);
    try {
      const { container, unmount } = render(
        <Tabs value="customers">
          <PageHeader
            title="Customers"
            tabs={
              <TabsList variant="line">
                <TabsTrigger value="customers">Customers</TabsTrigger>
                <TabsTrigger value="registrations">Registrations</TabsTrigger>
              </TabsList>
            }
          />
        </Tabs>,
      );
      expect(host.querySelector('[data-slot="tabs-list"]')).toBeTruthy();
      expect(host.textContent).toContain('Registrations');
      expect(container.querySelector('[data-slot="tabs-list"]')).toBeNull();
      unmount();

      const nested = render(
        <PageHeaderTabsTargetContext.Provider value="">
          <Tabs value="gateways">
            <PageHeader
              title="Payments"
              tabs={
                <TabsList variant="line">
                  <TabsTrigger value="gateways">Payment gateways</TabsTrigger>
                  <TabsTrigger value="bank">Bank transfer</TabsTrigger>
                </TabsList>
              }
            />
          </Tabs>
        </PageHeaderTabsTargetContext.Provider>,
      );
      expect(host.querySelector('[data-slot="tabs-list"]')).toBeNull();
      expect(nested.container.querySelector('[data-slot="tabs-list"]')).toBeTruthy();
      nested.unmount();
    } finally {
      host.remove();
    }
  });

  it('replaces redundant static header titles with PageHeader tabs on top-level tabbed Admin pages', () => {
    const css = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
    expect(css).toContain('.dashboard-page-header:has(.dashboard-page-tabs:not(:empty)) .breadcrumbs');
    for (const rel of [
      'features/customers/customer-directory.tsx',
      'features/platform-settings/page.tsx',
      'features/incidents/page.tsx',
      'features/retail-pricing/page.tsx',
      'features/assets/page.tsx',
    ]) {
      const source = readFileSync(join(appDir, rel), 'utf8');
      expect(source, `${rel} should pass primary section tabs into PageHeader`).toMatch(/<PageHeader[\s\S]*?tabs=/);
    }
  });

  it('guards submission while price editors ask whether to discard a draft', () => {
    for (const kind of ['text', 'media']) {
      const source = readFileSync(join(appDir, 'features/retail-pricing', `${kind}-editor.tsx`), 'utf8');
      expect(source).toContain('if (busy || conflict || confirmDiscard) return;');
      expect(source).toContain('{confirmDiscard ? <DialogFooter');
    }
  });

  it('prevents direct-child dialog buttons from stretching full width and keeps pricing history notes labeled', () => {
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(foundation).toContain(':where([data-slot="dialog-content"]) > :where([data-slot="button"]:not([data-slot="dialog-close"]))');
    expect(foundation).toContain('justify-self: start');
    const retailPage = readFileSync(join(appDir, 'features/retail-pricing/page.tsx'), 'utf8');
    expect(retailPage).toContain('Publication note:');
    expect(retailPage).not.toMatch(/<\/DialogHeader>\s*<Button[^>]*>[^<]*Refresh history/);
  });

  it('enforces four task-based Provider sections, a single default model workspace, and zero Provider member UI', () => {
    const shellSections = readFileSync(join(appDir, 'shell/ShellSections.tsx'), 'utf8');
    expect(shellSections).not.toMatch(/\['members',\s*t\(/);
    expect(shellSections).toContain("['config', t('Models and costs', '模型与成本')]");
    expect(shellSections).toContain("['keys', t('API keys & health', '密钥与健康')]");
    expect(shellSections).toContain("['settings', t('Settings', '设置')]");
    expect(shellSections).toContain("['usage', t('Usage & settlements', '用量与结算')]");
    const providerSettings = readFileSync(join(appDir, 'features/provider-business/ProviderSettings.tsx'), 'utf8');
    expect(providerSettings).not.toContain('../members');
    expect(providerSettings).not.toContain('Provider members');
    const providerAdmin = readFileSync(join(appDir, 'features/provider-business/admin.tsx'), 'utf8');
    expect(providerAdmin).not.toContain('/members');
    expect(providerAdmin).not.toContain('Manage Provider membership');
    expect(providerAdmin).not.toContain('No Provider members');
    const providerConfig = readFileSync(join(appDir, 'features/provider-business/ProviderConfigurationPage.tsx'), 'utf8');
    expect(providerConfig).toContain('<ProviderSettings');
    expect(providerConfig).toContain('<ProvidersView');
    expect(providerConfig).toContain('<ModelCosts');
    expect(providerConfig).not.toContain('<ProviderModelPolicySection');
    const providerList = readFileSync(join(appDir, 'features/providers/ProviderList.tsx'), 'utf8');
    expect(providerList).not.toMatch(/API keys, (?:models|offers), or members/);
  });

  it('distinguishes unconfigured Pending setup (API key not configured) from disabled API keys across Provider surfaces', () => {
    const providerSetup = readFileSync(join(appDir, 'features/providers/provider-setup.ts'), 'utf8');
    expect(providerSetup).toContain('configured_api_keys');
    expect(providerSetup).toContain("label: 'Pending setup'");
    expect(providerSetup).toContain("detail: 'API key not configured.'");
    expect(providerSetup).not.toContain('No API key connected.');
    const policySection = readFileSync(join(appDir, 'features/provider-business/ModelCosts.tsx'), 'utf8');
    expect(policySection).toContain('c.has_credential');
  });
  it('enforces unmistakable brand-tinted aria-pressed active state on shared Button choice/toggle controls', () => {
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(foundation).toContain('--choice-active-bg:');
    expect(foundation).toContain('--choice-active-fg:');
    expect(foundation).toContain('--choice-active-border:');
    const button = readFileSync(join(appDir, 'components/ui/button.tsx'), 'utf8');
    expect(button).toContain('aria-[pressed=true]:border-[var(--choice-active-border)]');
    expect(button).toContain('aria-[pressed=true]:bg-[var(--choice-active-bg)]');
    expect(button).toContain('aria-[pressed=true]:text-[var(--choice-active-fg)]');
    const customerShared = readFileSync(join(appDir, 'features/customers/create-company.tsx'), 'utf8');
    expect(customerShared).toContain('aria-pressed={!trimmedTrial}');
    expect(customerShared).toContain('aria-pressed={trimmedTrial === preset}');
    expect(customerShared).not.toContain("variant={!trialAmount.trim() ? 'secondary' : 'outline'}");
  });
  it('reserves Not published (未发布) for uncallable commercial models, uses concise Try (试用) on model cards, and never stamps Capabilities not published (能力未发布)', () => {
    const modelTable = readFileSync(join(appDir, 'features/models/components/ModelTable.tsx'), 'utf8');
    expect(modelTable).not.toContain('Capabilities not published');
    expect(modelTable).not.toContain('capabilities have not been published');
    expect(modelTable).not.toContain('Try in Chat');
    expect(modelTable).not.toContain('Try in Video');
    expect(modelTable).not.toContain('Open Generations');
    expect(modelTable).toContain('uiT("Not published")');
    expect(modelTable).toContain('uiT("Try")');
  });
  it('shows unit spread in standard price rows and keeps publication time in the detail sheet', () => {
    const page = readFileSync(join(appDir, 'features/retail-pricing/page.tsx'), 'utf8');
    expect(page).toContain('<DirectorySpread health={row.pricing_health} currency={row.currency}');
    expect(page).toContain('{date(price.published_at)}</SheetDescription>');
    expect(page).not.toContain('{date(row.published_at)}</TableCell>');
  });

  it('keeps the customer rate note outside scrollable pricing columns', () => {
    const page = readFileSync(resolve(process.cwd(), 'app/features/billing/page.tsx'), 'utf8');
    expect(page).toContain('aria-describedby={omittedRateCategories');
    expect(page).toMatch(/<\/Table><\/div>\{omittedRateCategories && <p id="billing-rate-note"/);
  });

  it('prevents fixed-layout table cells from bleeding text over adjacent columns and keeps bare table rules inside @layer base', () => {
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(foundation).toContain(':where(table.table-fixed, .billing-transactions, .billing-invoices, .gateway-request-table, .activity-charge-breakdown table, .operator-session-table table) :where(th, td)');
    expect(foundation).toContain('text-overflow: ellipsis');
    const overview = readFileSync(resolve(process.cwd(), 'app/styles/overview.css'), 'utf8');
    const operations = readFileSync(resolve(process.cwd(), 'app/styles/operations.css'), 'utf8');
    expect(operations).toMatch(/\.request-summary-time \{[^}]*white-space: normal/);
    expect(overview).toMatch(/\.gateway-table-status \{[^}]*max-inline-size: 100%[^}]*white-space: normal/);
    const shell = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
    expect(shell).not.toMatch(/^\s*(?:th|td)\s*\{/m);
  });
  it('enforces vertical rhythm on flex-column detail surfaces, CJK-safe title leading, and zero negative top margins on global intros/alerts', () => {
    const catalog = readFileSync(resolve(process.cwd(), 'app/styles/catalog.css'), 'utf8');
    expect(catalog).toMatch(/\.model-route-detail\s*\{[^}]*gap:\s*[1-9]\d*px;/);
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(foundation).toContain('> :where(p) + :where([data-slot="button"]) { margin-top: 0.75rem; }');
    const card = readFileSync(join(appDir, 'components/ui/card.tsx'), 'utf8');
    const dialog = readFileSync(join(appDir, 'components/ui/dialog.tsx'), 'utf8');
    expect(card).not.toContain('leading-none');
    expect(dialog).not.toContain('leading-none');
    const surfaces = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
    const overview = readFileSync(resolve(process.cwd(), 'app/styles/overview.css'), 'utf8');
    const shell = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
    expect(surfaces).not.toMatch(/\.provider-intro\s*\{[^}]*margin:\s*-/);
    expect(overview).not.toMatch(/\.operator-error\s*\{[^}]*margin:\s*-/);
    expect(shell).not.toMatch(/\.dashboard-login-(?:status|error|intro)\s*\{[^}]*\bmargin:/);
  });

  it('promotes ShellSectionTabs into #dashboard-page-tabs without stacking nested tab bars inside Guardrails or detail routes', () => {
    const shellSectionTabs = readFileSync(join(appDir, 'shell/ShellSectionTabs.tsx'), 'utf8');
    expect(shellSectionTabs).toContain("document.getElementById('dashboard-page-tabs')");
    expect(shellSectionTabs).toContain('createPortal(');
    expect(shellSectionTabs).toContain('models|routing|evaluations)\\/?$');
    expect(shellSectionTabs).toContain('settings|guardrails|events)\\/?$');
    for (const rel of [
      'features/guardrails/page.tsx',
      'features/platform-settings/registration-review.tsx',
      'features/branding/page.tsx',
      'features/platform/page.tsx',
    ]) {
      const source = readFileSync(join(appDir, rel), 'utf8');
      expect(source, `${rel} must not render a second stacked <TabsList>`).not.toContain('<TabsList');
    }
    const assetsPage = readFileSync(join(appDir, 'features/assets/page.tsx'), 'utf8');
    expect(assetsPage).toContain('tabs={');
    expect(assetsPage).toContain('<TabsList variant="line"');
    const shellCss = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
    expect(shellCss).toContain('.dashboard-page-header { position: sticky; top: 0; z-index: 18; display: flex; flex: 0 0 var(--dashboard-header-height); min-height: var(--dashboard-header-height); align-items: center; gap: 10px; padding-block: 0;');
  });

  it('uses one page-gutter token for header tabs and page content, and wraps tabs below the desktop rail breakpoint', () => {
    const surfaces = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
    const shell = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(surfaces).toContain('--page-gutter: clamp(24px, 4vw, 64px)');
    expect(surfaces).toContain('padding-inline: var(--page-gutter)');
    expect(surfaces).toContain('@media (max-width: 1080px)');
    expect(surfaces).toContain('--page-gutter: 24px');
    expect(surfaces).toContain('@media (max-width: 767px)');
    expect(surfaces).toContain('--page-gutter: 18px');
    expect(surfaces).toContain('@media (max-width: 959px)');
    expect(surfaces).toContain('.dashboard-page-header:has(.dashboard-page-tabs:not(:empty)) .dashboard-page-tabs { order: 10; flex: 1 0 100%;');
    expect(shell).toContain('.page-content { width: 100%; max-width: none; flex: 1 0 auto; margin: 0; padding-block: 24px 72px; }');
    expect(foundation).not.toMatch(/\.page-content\s*\{[^}]*padding:/);
    const modelsCss = readFileSync(resolve(process.cwd(), 'app/features/models/models.css'), 'utf8');
    expect(surfaces).not.toMatch(/>\s*\.gateway-route-content\s*\{[^}]*max-width:\s*\d+/);
    expect(modelsCss).not.toMatch(/\.public-models-main\s*>\s*\*\s*\{[^}]*max-width:\s*\d+/);
  });

  it('reveals the selected header tab after portal selection and strip resize without moving focus', () => {
    const shell = readFileSync(join(appDir, 'shell/ShellHeader.tsx'), 'utf8');
    const start = shell.indexOf('function revealSelectedTab');
    const effect = shell.slice(start, shell.indexOf('}, []);', start));
    expect(effect).toContain('aria-selected="true"');
    expect(effect).toContain('new MutationObserver(revealSelectedTab)');
    expect(effect).toContain('new ResizeObserver(revealSelectedTab)');
    expect(effect).toContain('host.scrollLeft');
    expect(effect).not.toMatch(/scrollIntoView|\.focus\(/);
  });

  it('keeps the price row available for focus on editor cancellation', () => {
    const page = readFileSync(join(appDir, 'features/retail-pricing/page.tsx'), 'utf8');
    expect(page).toContain('if (conflict) reloadFresh();');
    expect(page).not.toContain('if (!pending) { setEditor(null); reloadFresh(); }');
  });

  it('keeps dialog framing, bounded scroll, and close affordances in the shared primitive', () => {
    const dialog = readFileSync(join(appDir, 'components/ui/dialog.tsx'), 'utf8');
    const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    expect(dialog).toContain('max-h-[90dvh]');
    expect(dialog).toContain('overflow-y-auto');
    expect(dialog).toContain('overscroll-contain');
    expect(dialog).toContain('leading-snug');
    expect(dialog).toContain('size-8 items-center justify-center rounded-md');
    expect(foundation).toContain(':has(> [data-slot="dialog-close"])) > :where([data-slot="dialog-header"])');
    const setup = readFileSync(join(appDir, 'features/customers/setup.tsx'), 'utf8');
    const library = readFileSync(join(appDir, 'features/library/page.tsx'), 'utf8');
    expect(setup).not.toMatch(/<DialogTitle[^>]*pr-/);
    expect(library).not.toMatch(/<DialogTitle[^>]*pr-/);
  });

  it('keeps chart legend labels on a CJK-safe line height', () => {
    const chart = readFileSync(join(appDir, 'components/ui/chart.tsx'), 'utf8');
    const activity = readFileSync(join(appDir, 'features/executions/components/ActivityCharts.tsx'), 'utf8');
    expect(chart).not.toContain('leading-none');
    expect(activity).not.toContain('leading-none');
  });

  it('keeps the default bounded dialog frame in DialogContent instead of repeating it at call sites', () => {
    const violations: string[] = [];
    for (const file of tsxFiles) {
      const source = readFileSync(file, 'utf8');
      for (const match of source.matchAll(/<DialogContent\b[\s\S]*?>/g)) {
        if (match[0].includes('max-h-[90dvh]') && match[0].includes('overflow-y-auto')) {
          const line = source.slice(0, match.index ?? 0).split('\n').length;
          violations.push(`${relative(appDir, file)}:${line}`);
        }
      }
    }
    expect(violations).toEqual([]);
  });

  it('resolves PageHeader and ShellSectionTabs portal hosts after hydration and renders one billing tab strip', () => {
    const pageHeader = readFileSync(join(appDir, 'components/PageHeader.tsx'), 'utf8');
    const sectionTabs = readFileSync(join(appDir, 'shell/ShellSectionTabs.tsx'), 'utf8');
    expect(pageHeader).toContain('useState<HTMLElement | null>(null)');
    expect(sectionTabs).toContain('useState<HTMLElement | null>(null)');
    expect(pageHeader).not.toContain("typeof document !== 'undefined' && actionsTargetId");
    expect(sectionTabs).not.toContain("typeof document !== 'undefined' ? document.getElementById('dashboard-page-tabs')");
    const billing = readFileSync(join(appDir, 'features/billing/page.tsx'), 'utf8');
    expect(billing).not.toContain('hasShellHeaderTabs');
    expect(billing).not.toContain('<TabsList');
  });

  it('scopes Provider API key forms, icons, and integrations without cross-brand OpenRouter defaults', () => {
    const providerEditor = readFileSync(join(appDir, 'features/providers/components/ProviderEditor.tsx'), 'utf8');
    const providersView = readFileSync(join(appDir, 'features/providers/components/ProvidersView.tsx'), 'utf8');
    const integrationSettings = readFileSync(join(appDir, 'features/providers/components/IntegrationSettings.tsx'), 'utf8');

    expect(providerEditor).not.toContain("activeConnection?.adapter ?? 'openrouter'");
    expect(providerEditor).not.toContain('<IntegrationSettings');
    expect(providerEditor).toContain('!activeConnection && !isScopedToProvider');
    expect(providerEditor).toContain('allowOpenRouterAdapter');
    expect(providersView).not.toContain('<ProviderLogo');
    expect(providersView).toContain('<IconKey');
    expect(integrationSettings).toContain('gatewayIntegrationTypes');
    expect(integrationSettings).not.toContain('Object.entries(integrationLabels).map');
  });

  it('forbids inline object literals on <Navigate> state/to props and keeps PageSkeletons labels sr-only', () => {
    const navigateViolations: string[] = [];
    for (const file of tsxFiles) {
      const source = readFileSync(file, 'utf8');
      for (const match of source.matchAll(/<Navigate\b[\s\S]*?\/>/g)) {
        if (/\b(?:state|to)=\{\{/.test(match[0])) {
          const line = source.slice(0, match.index ?? 0).split('\n').length;
          navigateViolations.push(`${relative(appDir, file)}:${line}`);
        }
      }
    }
    expect(navigateViolations).toEqual([]);

    const pageSkeletons = readFileSync(join(appDir, 'components/PageSkeletons.tsx'), 'utf8');
    expect(pageSkeletons).not.toContain('text-sm text-muted-foreground">{label}');
    expect(pageSkeletons).toContain('<span className="sr-only">{label}</span>');
  });

  it('keeps top navigation bars completely transparent when unscrolled and frosted glass when scrolled', () => {
    const publicHeaderCss = readFileSync(resolve(process.cwd(), '../../branding/public-header.css'), 'utf8');
    const docsStylesCss = readFileSync(resolve(process.cwd(), '../docs/src/styles.css'), 'utf8');
    const modelsCss = readFileSync(join(appDir, 'features/models/models.css'), 'utf8');
    const foundationCss = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
    const shellHeader = readFileSync(join(appDir, 'shell/ShellHeader.tsx'), 'utf8');
    const publicModelsPage = readFileSync(join(appDir, 'features/models/public-page.tsx'), 'utf8');

    expect(publicHeaderCss).toContain('background:transparent; border-bottom:1px solid transparent; box-shadow:none; -webkit-backdrop-filter:none; backdrop-filter:none;');
    expect(publicHeaderCss).toContain(":is(html.is-scrolled, :root[data-scrolled='true']) .public-header");
    expect(publicHeaderCss).toContain('backdrop-filter:saturate(180%) blur(20px)');

    expect(docsStylesCss).toContain('html.is-scrolled header.header');
    expect(docsStylesCss).toContain('backdrop-filter: saturate(180%) blur(20px)');

    expect(modelsCss).toContain(':is(.page-content, .public-models-main):has(.models-empty)');
    expect(modelsCss).toContain('.public-models-main > [data-slot="sidebar-wrapper"]:has(.models-empty),');
    expect(modelsCss).toContain('.public-models-main > [data-slot="sidebar-wrapper"] > .models-empty');
    expect(modelsCss).toContain('.public-models-topbar { position: sticky;');
    expect(modelsCss).toContain('background: transparent; border-bottom: 1px solid transparent;');
    expect(modelsCss).toContain('.public-models-topbar[data-scrolled="true"]');
    expect(publicModelsPage).toContain('data-scrolled={scrolled ? \'true\' : undefined}');

    expect(foundationCss).toContain('.dashboard-page-header { background: transparent; -webkit-backdrop-filter: none; backdrop-filter: none; }');
    expect(foundationCss).toContain('.dashboard-page-header[data-scrolled="true"]');
    expect(foundationCss).not.toContain('color-mix(in srgb, var(--background) 94%, transparent)');
    expect(shellHeader).toContain('data-scrolled={scrolled ? \'true\' : undefined}');
  });

  it('enforces a single unified credit-governed workflow with aria-pressed credit modes and zero operating_mode UI splits', () => {
    for (const rel of [
      'shell/admin-navigation.ts',
      'shell/ShellNavigation.tsx',
      'shell/ShellSectionTabs.tsx',
      'features/platform-settings/page.tsx',
      'features/account/settings-navigation.tsx',
      'features/account/settings-shell.tsx',
      'features/billing/page.tsx',
      'features/providers/ProviderList.tsx',
      'features/providers/components/ProviderConnectDialog.tsx',
    ]) {
      const source = readFileSync(join(appDir, rel), 'utf8');
      expect(source, `${rel} must not split UI on operating_mode === 'internal'`).not.toContain("operating_mode === 'internal'");
      expect(source, `${rel} must not split UI on operating_mode !== 'internal'`).not.toContain("operating_mode !== 'internal'");
    }

    const creditEditor = readFileSync(join(appDir, 'features/customers/customer-shared.tsx'), 'utf8');
    expect(creditEditor).toContain("aria-pressed={creditMode === 'prepaid'}");
    expect(creditEditor).toContain("aria-pressed={creditMode === 'fixed'}");
    expect(creditEditor).toContain("aria-pressed={creditMode === 'unlimited'}");
    expect(creditEditor).toContain('unlimited_credit: unlimitedCredit');

    const accountBilling = readFileSync(join(appDir, 'features/billing/AccountBilling.tsx'), 'utf8');
    expect(accountBilling).toContain('!unlimited && BigInt(account.available_nanos) <= 0n');
    expect(accountBilling).not.toContain('border-dashed border-border/70');

    const topupFunding = readFileSync(join(appDir, 'features/billing/TopupFunding.tsx'), 'utf8');
    expect(topupFunding).not.toContain('border-dashed border-border/70');
    expect(topupFunding).toContain('data-testid="topup-unavailable-panel"');

    const operationsCss = readFileSync(resolve(process.cwd(), 'app/styles/operations.css'), 'utf8');
    expect(operationsCss).not.toMatch(/\.billing-account\s*\{[^}]*max-width\s*:/);

    const discountDialog = readFileSync(join(appDir, 'features/provider-business/ModelDiscountDialog.tsx'), 'utf8');
    expect(discountDialog).toContain('aria-pressed={discountPercent === preset}');

    const pricingHealth = readFileSync(join(appDir, 'features/retail-pricing/pricing-health.tsx'), 'utf8');
    expect(pricingHealth).toContain("supply === 'inactive' || supply === 'unconfigured'");
    expect(pricingHealth).toContain('money(rate.purchase, currency)');
    expect(pricingHealth).toContain('money(rate.selling, currency)');
  });

  it('places customer Account type at the top of CreateCompany and keeps organizationName separate from personName', () => {
    const createCompany = readFileSync(join(appDir, 'features/customers/create-company.tsx'), 'utf8');
    const formStart = createCompany.indexOf('<form onSubmit={submit}');
    const accountTypePos = createCompany.indexOf("aria-pressed={mode === 'personal'}", formStart);
    const firstInputPos = createCompany.indexOf('<Input', formStart);
    expect(formStart).toBeGreaterThan(-1);
    expect(accountTypePos).toBeGreaterThan(formStart);
    expect(accountTypePos).toBeLessThan(firstInputPos);
    expect(createCompany).toContain('const [organizationName, setOrganizationName]');
    expect(createCompany).toContain('const [personName, setPersonName]');
    expect(createCompany).not.toContain('Organization (optional)');
    expect(createCompany).not.toContain('归属组织（可选）');

    const customerPricingDialogs = readFileSync(join(appDir, 'features/customers/customer-pricing-dialogs.tsx'), 'utf8');
    expect(customerPricingDialogs).toContain('aria-pressed={discountInput.trim() === String(preset)}');
    expect(customerPricingDialogs).not.toContain("variant={discountInput.trim() === String(preset) ? 'default' : 'outline'}");
  });
});

it('keeps the model usage CSV and summary grouped across offer revisions without pooling currencies', () => {
  const source = readFileSync(resolve('app/features/provider-business/admin.tsx'), 'utf8');
  expect(source).toContain("usageOnly ? '&usage_only=true' : ''");
  expect(source).toContain('if (controller.signal.aborted) throw reason');
  expect(source.match(/textUsageByModel\(data\)\.map/g)).toHaveLength(2);
  expect(source).toContain('JSON.stringify([model_alias, currency])');
  expect(source).toContain('BigInt(total[k]) + BigInt(row[k])');
});

it('requires complete empty usage and ledger lists for the shared provider placeholder', () => {
  const source = readFileSync(resolve('app/features/provider-business/admin.tsx'), 'utf8');
  expect(source).toContain('data?.balances?.length === 0 && data?.settlements?.length === 0');
  expect(source).toMatch(/data\?\.consumption\?\.length === 0 &&\s*data\?\.media_consumption\?\.length === 0 && \(internal \|\| emptyLedger\)/);
});

it('keeps model mapping actions outside the scrollable advanced settings', () => {
  const form = readFileSync(resolve(process.cwd(), 'app/features/providers/components/ModelMappingForm.tsx'), 'utf8');
  expect(form).not.toContain('model-form-heading');
  expect(form).toMatch(/<details[\s\S]+<\/details>\s*<\/div>\s*<DialogFooter/);
  expect(form).toContain('showVideoSettings &&');
});

it('preserves visited panel state without mounting unvisited panels', () => {
  const view = (selected: string) => <Tabs value={selected}>
    <TabsContent value="first"><input aria-label="First draft" /></TabsContent>
    <TabsContent value="second"><input aria-label="Second draft" /></TabsContent>
  </Tabs>;
  const page = render(view('first'));
  expect(page.queryByLabelText('Second draft')).toBeNull();
  const draft = page.getByLabelText('First draft') as HTMLInputElement;
  draft.value = 'unfinished';
  page.rerender(view('second'));
  expect(page.getByRole('tabpanel').contains(draft)).toBe(false);
  page.rerender(view('first'));
  expect(page.getByLabelText('First draft')).toBe(draft);
  expect(draft.value).toBe('unfinished');
});

it('fills the route body when the empty state is its direct child', () => {
  const css = readFileSync(resolve('app/styles/surfaces.css'), 'utf8');
  expect(css).toMatch(/\.gateway-route-content > div:not\(\[hidden\]\) > \[data-slot="empty"\],[^{]*\{[^}]*flex: 1 0 auto/);
});

it('keeps tbody row headers on cell metrics and fills 404 empty states', () => {
  const appDir = resolve(process.cwd(), 'app');
  const table = readFileSync(join(appDir, 'components/ui/table.tsx'), 'utf8');
  expect(table).toContain('[&[scope=row]]:h-auto');
  expect(table).toContain('[&[scope=row]]:py-3.5');
  const surfaces = readFileSync(join(appDir, 'styles/surfaces.css'), 'utf8');
  expect(surfaces).toMatch(/\.not-found-empty \{[^}]*flex: 1 1 auto;[^}]*justify-content: center/);
});

it('opens the archive after mobile history releases its focus scope', () => {
  const layout = readFileSync(resolve('app/features/generations/GenerationsLayout.tsx'), 'utf8');
  expect(layout).toMatch(/onCloseAutoFocus: event => \{\s*if \(pendingArchive.current\)/);
  expect(layout).toMatch(/pendingArchive.current = openArchive;\s*setOpenMobile\(false\)/);
});

it('keeps routing ranges with advanced controls and starts with the rule name', () => {
  const editor = readFileSync(resolve('app/features/routing/page.tsx'), 'utf8');
  expect(editor.indexOf('id="pool-name"')).toBeLessThan(editor.indexOf('aria-expanded={advancedPool}'));
  expect(editor).toMatch(/\{advancedPool && <p[^>]*>\s*\{t\(\s*'Higher priority/);
});

it('keeps financial request inspection inside the admin report', () => {
  const report = readFileSync(resolve('app/features/commercial-position/page.tsx'), 'utf8');
  expect(report).not.toContain('/executions#gateway-attempt');
  expect(report).toContain('aria-expanded={expanded === attempt.attempt}');
});

it('describes incomplete evidence as a record condition in financial reports', () => {
  const report = readFileSync(resolve('app/features/commercial-position/page.tsx'), 'utf8');
  expect(report).toContain('Incomplete records');
  expect(report).not.toContain('待核对请求');
});

it('keeps wrapped TabsList height expandable, scopes .key-example headers off Tabs, and spaces login OAuth/error stacks cleanly', () => {
  const tabs = readFileSync(resolve('app/components/ui/tabs.tsx'), 'utf8');
  expect(tabs).toContain('group-data-[orientation=horizontal]/tabs:min-h-9');
  expect(tabs).not.toContain('group-data-[orientation=horizontal]/tabs:h-9');

  const foundation = readFileSync(resolve('app/styles/foundation.css'), 'utf8');
  expect(foundation).toContain('.key-example > div:not([data-slot="tabs"])');
  expect(foundation).not.toContain('.key-example > div {');
  expect(foundation).toMatch(/\.key-example pre \{[^}]*white-space: pre-wrap;[^}]*overflow-wrap: anywhere;/);

  const shell = readFileSync(resolve('app/styles/shell.css'), 'utf8');
  expect(shell).toContain('.dashboard-login-card > .dashboard-login-error { margin-bottom: 16px; }');
  expect(shell).toContain('.dashboard-login-oauth { display: grid; gap: 12px; margin-bottom: 16px; }');

  const loginPage = readFileSync(resolve('app/features/login/page.tsx'), 'utf8');
  const registerPage = readFileSync(resolve('app/features/login/register-page.tsx'), 'utf8');
  expect(loginPage).not.toContain('bg-background px-2');
  expect(registerPage).not.toContain('bg-background px-2');
});

it('keeps every standalone auth/consent page on the unified .dashboard-login single-panel stage and keeps disabled-checked checkboxes legible', () => {
  const standalonePages = [
    'app/features/login/page.tsx',
    'app/features/login/register-page.tsx',
    'app/features/login/reset-page.tsx',
    'app/features/login/setup-page.tsx',
    'app/features/invitations/accept-page.tsx',
    'app/features/connect/page.tsx',
  ];
  for (const file of standalonePages) {
    const source = readFileSync(resolve(file), 'utf8');
    expect(source, file).toContain('dashboard-login');
    expect(source, file).toContain('dashboard-login-topbar');
    expect(source, file).toContain('dashboard-login-stage');
  }
  const connectPage = readFileSync(resolve('app/features/connect/page.tsx'), 'utf8');
  expect(connectPage).toContain('max-w-[600px]');
  expect(connectPage).not.toContain('lg:grid-cols-[minmax(0,1fr)_22rem]');
  expect(connectPage).not.toContain('ArrowUpRight');
  expect(connectPage).not.toContain('className="-ml-2"');

  const checkbox = readFileSync(resolve('app/components/ui/checkbox.tsx'), 'utf8');
  expect(checkbox).toContain('disabled:data-[state=checked]:opacity-75');
});

it('keeps forms and text inputs out of Alert banners across the dashboard', () => {
  const offenders: string[] = [];
  for (const file of collectTsxFiles(resolve('app'))) {
    const source = readFileSync(file, 'utf8');
    for (const match of source.matchAll(/<Alert\b[^>]*>[\s\S]*?<\/Alert>/g)) {
      if (/<(form|Input|Textarea)\b/.test(match[0])) {
        offenders.push(relative(resolve('app'), file));
      }
    }
  }
  expect(offenders).toEqual([]);
});

it('defaults Playground maxTokens to Model default (null) and enforces strict non-same-origin sandboxed HTML preview', () => {
  const playground = readFileSync(resolve('app/features/playground/components/PlaygroundView.tsx'), 'utf8');
  expect(playground).not.toContain('?? 4096');
  expect(playground).toContain('if (maxTokens !== null)');
  expect(playground).toContain('setMaxTokens(null)');

  const previewLogic = readFileSync(resolve('app/features/playground/web-preview.ts'), 'utf8');
  expect(previewLogic).toContain("export const SANDBOX_IFRAME_PERMISSIONS = 'allow-scripts';");
  expect(previewLogic).not.toContain('allow-same-origin');
  expect(previewLogic).toContain("default-src 'none'");

  const previewUi = readFileSync(resolve('app/features/playground/components/WebArtifactPreview.tsx'), 'utf8');
  expect(previewUi).toContain('sandbox={SANDBOX_IFRAME_PERMISSIONS}');
  expect(previewUi).toContain('referrerPolicy="no-referrer"');
  expect(previewUi).not.toContain('allow-same-origin');
  expect(previewUi).toContain("aria-pressed={mode === 'preview'}");
  expect(previewUi).toContain("aria-pressed={mode === 'response'}");
});

describe('Provider setup and shared pricing', () => {
  it('separates Provider Edit key strictly from endpoint editing across all Providers without brand hardcoding', () => {
    const editor = readFileSync(resolve(process.cwd(), 'app/features/providers/components/ProviderEditor.tsx'), 'utf8');
    const providersView = readFileSync(resolve(process.cwd(), 'app/features/providers/components/ProvidersView.tsx'), 'utf8');
    const connectDialog = readFileSync(resolve(process.cwd(), 'app/features/providers/components/ProviderConnectDialog.tsx'), 'utf8');
    const integrationSettings = readFileSync(resolve(process.cwd(), 'app/features/providers/components/IntegrationSettings.tsx'), 'utf8');
    const providerSettings = readFileSync(resolve(process.cwd(), 'app/features/provider-business/ProviderSettings.tsx'), 'utf8');
    const providerList = readFileSync(resolve(process.cwd(), 'app/features/providers/ProviderList.tsx'), 'utf8');

    // Never hardcode Google-only special cases across Provider credential surfaces
    expect(editor).not.toContain('const simpleKey');
    expect(editor).not.toContain("rawSlug === 'google-ai-studio'");
    expect(providersView).not.toContain('const googleKey');
    expect(connectDialog).not.toContain("preset.id !== 'google'");
    expect(integrationSettings).not.toContain("providerSlug === 'google-ai-studio'");

    // All built-in brand slug aliases normalize through the shared helper
    expect(editor).toContain('resolveBuiltinBrandSlug');
    expect(providersView).toContain('resolveBuiltinBrandSlug');
    expect(integrationSettings).toContain('resolveBuiltinBrandSlug');
    expect(providerSettings).toContain('resolveBuiltinBrandSlug');

    // Edit key and Edit endpoint are cleanly separated dialogs; duplicate Enabled checkbox is gone from ProviderEditor
    expect(providersView).toContain("editMode === 'key'");
    expect(providersView).toContain("editMode === 'endpoint'");
    expect(editor).not.toContain('Enabled for inference');
    expect(editor).not.toContain('vendor-confirm-disable');
    expect(editor).toContain('Endpoint settings');

    // Provider deletion copy must never re-introduce retired Provider member terminology
    expect(providerList).not.toContain('active members');
    expect(providerList).not.toContain('有效成员');
  });

  it('preserves the public tariff when adding another route', () => {
    const actions = readFileSync(resolve(process.cwd(), 'app/features/provider-business/provider-model-actions.ts'), 'utf8');
    expect(actions).toContain('const resolvedPublicModelId = primary?.model.public_model_id ?? offer?.public_model_id ?? null;');
    expect(actions).toContain('const retail = retailPrices.get(publicId) ?? null;');
    expect(actions).toContain('!existingRetail || (!isShared && pricing.updateCustomerPrice)');
    expect(actions).toContain('model_alias: publicId');
  });
});

it('keeps wide tables inside the dialog grid on mobile', () => {
  const dialog = readFileSync(resolve(process.cwd(), 'app/components/ui/dialog.tsx'), 'utf8');
  expect(dialog).toContain('grid grid-cols-1');
  for (const file of ['branding/page.tsx', 'account/AccountProfile.tsx']) {
    const page = readFileSync(resolve(process.cwd(), 'app/features', file), 'utf8');
    expect(page).not.toMatch(/type="file"[^>]*className="sr-only"/);
  }
});

it('enforces Niu brand mark in admin rail, narrow 2x3 six-tab layout, canonical supplier routes, and local-time defaults', () => {
  const shellNav = readFileSync(resolve(process.cwd(), 'app/shell/ShellNavigation.tsx'), 'utf8');
  expect(shellNav).not.toContain('IconShieldLock');
  const surfaces = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
  expect(surfaces).toContain('.app-shell .main-panel');
  expect(surfaces).toContain('border-radius: 20px');
  expect(surfaces).toContain('.app-shell .main-panel::-webkit-scrollbar');
  expect(surfaces).toContain('margin-block: 20px');
  expect(surfaces).toContain('background-clip: padding-box');
  expect(surfaces).toContain('@supports (-moz-appearance: none)');
  expect(surfaces).toContain('grid-template-columns: repeat(3, minmax(0, 1fr))');
  const modelsCss = readFileSync(resolve(process.cwd(), 'app/features/models/models.css'), 'utf8');
  expect(modelsCss).toContain('.public-models-main');
  expect(modelsCss).toContain('border-radius: 20px');
  const shellCss = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
  expect(shellCss).toContain('.dashboard-login-card');
  expect(shellCss).not.toContain('radial-gradient');
  for (const file of [
    'overview/page.tsx',
    'billing/page.tsx',
    'keys/components/KeyDetailView.tsx',
    'workspace/settings-page.tsx',
  ]) {
    const src = readFileSync(resolve(process.cwd(), 'app/features', file), 'utf8');
    expect(src).not.toContain('bg-card');
  }
  const providerDir = readFileSync(resolve(process.cwd(), 'app/shell/useProviderDirectory.ts'), 'utf8');
  expect(providerDir).toContain("'consumption'");
  expect(providerDir).toContain("'offers'");
  const grants = readFileSync(resolve(process.cwd(), 'app/features/customers/grants.tsx'), 'utf8');
  expect(grants).not.toContain("timeZone: 'UTC'");
  const rejectDialog = readFileSync(resolve(process.cwd(), 'app/features/platform-settings/registration-dialogs.tsx'), 'utf8');
  expect(rejectDialog).toContain('if (!trimmedNote)');
  const agreements = readFileSync(resolve(process.cwd(), 'app/features/provider-business/ProviderProcurementAgreements.tsx'), 'utf8');
  expect(agreements).not.toContain('/connections`');
  const pageHeader = readFileSync(resolve(process.cwd(), 'app/components/PageHeader.tsx'), 'utf8');
  expect(pageHeader).not.toContain('headerTitle.textContent');
  expect(pageHeader).toContain('PageHeaderRouteTitleContext');
  const theme = readFileSync(resolve(process.cwd(), 'app/shell/theme.ts'), 'utf8');
  expect(theme).not.toContain('style.colorScheme =');
  const printCss = readFileSync(resolve(process.cwd(), 'app/styles/print.css'), 'utf8');
  expect(printCss).toMatch(/@page\s*\{[\s\S]*background:\s*#ffffff;/);
  for (const file of ['grants.tsx', 'gift-corrections.tsx', 'unit-accounts.tsx']) {
    const src = readFileSync(resolve(process.cwd(), 'app/features/customers', file), 'utf8');
    expect(src).toContain('hasControlCharacters');
  }
});

describe('Provider first connection', () => {
  it('keeps presets key-first and separates reference, cost and retail', () => {
    const dialog = readFileSync(resolve('app/features/providers/components/ProviderConnectDialog.tsx'), 'utf8');
    const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
    expect(dialog.indexOf('id="preset-key"')).toBeGreaterThan(0);
    expect(dialog.indexOf('<details')).toBeGreaterThan(dialog.indexOf('id="preset-key"'));
    expect(dialog.indexOf('id="preset-base"')).toBeGreaterThan(dialog.indexOf('<details'));
    for (const field of ['public_reference', 'openrouter', 'selling_price', 'context_tiers',
      'cached_prompt_rate', 'cache_write_prompt_rate', 'reasoning_completion_rate']) {
      expect(costs).toContain(field);
    }
    expect(costs).toContain('expected_revision: offer.revision');
    expect(costs).not.toContain('localStorage');
  });
});

it('includes configured commercial models without equating a saved quote with verified availability', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain('configuredModels(token, providerId, controller.signal)');
  expect(costs).toContain('m.vendor_id === c.id && !m.owner_funded');
  expect(costs).toContain('discovered.has(JSON.stringify([c.id, m.alias]))');
  expect(costs).toContain('callable_ready: false');
});

it('keeps existing provider model selection scoped and route edits faithful', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  const picker = readFileSync(resolve('app/features/provider-business/AddChannelModels.tsx'), 'utf8');
  const mapping = readFileSync(resolve('app/features/providers/components/ModelMappingForm.tsx'), 'utf8');
  expect(costs).toContain('upstream_models: models');
  expect(costs).toContain('model: mapping.m');
  expect(picker).toContain('m.vendor_id === key');
  expect(picker).toContain('onAdd(connection, selected, !lookup && publish');
  expect(picker).toContain('setSelected([])');
  expect(picker).toContain('Choose other models');
  expect(costs).toContain('retail_publication_consent: publish');
  expect(costs).toContain('recent.models.includes(m.upstream_model)');
  expect(mapping).toContain('setCapabilities(model?.capabilities ?? defaultCapabilitiesForAdapter(adapter))');
  expect(mapping).not.toContain('...emptyCapabilities()');
});

describe('Model onboarding decisions', () => {
  const feature = (path: string) => readFileSync(resolve('app/features', path), 'utf8');
  it('keeps a resolved agreement separate from discounted costs after re-verification', () => {
    const editor = feature('provider-business/ModelCosts.tsx');
    expect(editor).toContain('m.pricing_details?.agreement_reference');
    expect(editor).toContain('const baseline = published && published.currency === offer?.currency ? published : agreed');
    expect(editor).toContain('const original = comparable ? quoted : current');
    expect(editor).toContain('Keep current cost');
  });
  it('continues key discovery after navigating to the scoped model list', () => {
    const costs = feature('provider-business/ModelCosts.tsx');
    expect(costs).toContain('readOnboarding(token, target.id, controller.signal)');
    expect(costs).toContain('readOnboarding(token, job.key, controller.signal)');
    expect(costs).toContain('resumedKey.current !== target.id');
    expect(costs).toContain('setJob({ key: target.id, id: latest.id, models: [] })');
    expect(costs).toContain('setRecent(job.models.length ?');
  });
  it('keeps discovery and custom routing reachable and distinguishes live readiness', () => {
    const page = feature('route-pools/page.tsx');
    expect(page).toContain('<ModelDirectory');
    expect(page).toContain('<RoutePoolsView');
    const directory = feature('provider-business/ModelDirectory.tsx');
    expect(directory).toContain('callable_ready');
    expect(directory).toContain('m.callable === true');
    expect(directory).toContain('workspaceModelsHref(workspace, workspaces)');
    expect(directory).toContain('upstream_model');
    expect(directory).toContain('record?.operator_disabled ??');
    for (const file of ['ModelCosts', 'MediaRatePublisher']) {
      expect(feature(`provider-business/${file}.tsx`)).toContain('<PricingCurrencyNotice');
    }
    expect(directory).toContain('search.set(\'key\'');
  });
  it('uses the channel endpoint for verification currency while honoring explicit budgets', () => {
    const budget = feature('providers/use-probe-budget.tsx');
    expect(budget).toContain('new URL(base).hostname');
    expect(budget).toContain('override ??');
    expect(budget).toContain('endpointCurrency(base) ??');
    expect(feature('provider-business/AddChannelModels.tsx')).toContain('useProbeBudget(connection?.api_base)');
    expect(feature('providers/components/ProviderConnectDialog.tsx')).toContain('useProbeBudget(base)');
  });
  it('keeps the requested upstream ID and initial pricing scope across screens', () => {
    const picker = feature('provider-business/AddChannelModels.tsx');
    expect(picker).toContain('requestedModel ? [requestedModel] : []');
    expect(picker).toMatch(/exact\s*\? m.id === exact/);
    expect(picker).toContain('list.bands.map');
    expect(picker).toContain('list.effective_until_epoch');
    expect(picker).toContain('list.write_ceiling');
    expect(picker).toContain('selected.some((id) => !available.some');
    expect(picker).toContain('disabled={changed || !connection || busy || !catalog || !selected.length || (!lookup && wrongBudget)}');
    expect(picker).toContain('onAdd(connection, selected, !lookup && publish, { probeCurrency, capNanos: lookup ? 0 : capNanos }, lookup)');
    expect(feature('providers/ProviderList.tsx')).not.toContain('models active');
    expect(feature('customers/customer-pricing.tsx')).not.toMatch(/selectedIds\.size\s*>\s*0\s*\?\s*visibleRows/);
  });
  it('limits a model-specific trial to the requested model and time', () => {
    expect(feature('models/components/ModelTable.tsx')).toContain('trialModels: [pendingTry.model.id]');
    const trial = feature('generations/QuickKeyDialog.tsx');
    const trialView = feature('playground/components/PlaygroundView.tsx');
    expect(trialView).toContain('!preferredKey && draft.ready');
    expect(trialView).toContain('!selectedKeyId || missingTrialAccess');
    expect(trialView).toContain("model === '*' || model === trialModel");
    expect(trial).toContain('allowed_models: trialModels');
    expect(trial).toMatch(/trialModels\s*\?\s*3600/);
  });
});

it('keeps model costs structured, percentage-paid and scoped to a single verification job', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain('BigInt(n) * BigInt(bps)');
  expect(costs).not.toContain('/agreements/parse');
  expect(costs).toContain('operator_disabled: !unpricedImport');
  expect(costs).toContain('awaitingInitialPrice(c, m, !!offer)');
  expect(costs).toContain('verify.unpricedImport');
  expect(costs).toContain('verify_model: true');
  expect(costs).toContain('probe_budget_authorized: !lookup');
  expect(costs).toContain('settlement_quote:');
  expect(costs).toContain('fx > 0n && confirmed');
  expect(costs).toContain('minimum_input_tokens');
  expect(costs).toContain('setConfirmed(false)');
  expect(costs).toContain('publish_at_cost_consent: publishAtCost');
  expect(costs).toContain('onClick={() => void save(!editing)}');
  expect(costs).toContain('onClick={() => void save()}');
  expect(costs).toContain('resumed_verification_jobs');
  expect(costs).toContain('probe_budget_currency: limit.probeCurrency');
  expect(costs).not.toContain('!cost && !m.configuredOnly');
  expect(costs).not.toContain('setTimeout(() => void load()');
  expect(costs).toContain('model.probe_status === \'verified\'');
});

it('keeps the payment preview and submission on the same amount', () => {
  const page = readFileSync(resolve('app/features/provider-business/admin.tsx'), 'utf8');
  expect(page).toContain('remainingNanos.toString()');
  expect(page).toContain('paymentNanos.toString()');
  expect(page).not.toContain('<ProviderModels');
  expect(page).not.toContain('administration?days=90');
});

it('uses the reviewed single-run limit for provider operations', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain('probe_budget_cap_nanos: limit.capNanos');
  expect(costs).toContain('resetBudget(currency)');
  expect(costs).toContain('budgetFields(busy)');
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  expect(keys).not.toContain('DEFAULT_PROBE_CAP_NANOS');
  expect(keys).toContain('probe_budget_cap_nanos: capNanos');
});

it('keeps the connection result and groups discoveries under the mapped price', () => {
  const connect = readFileSync(resolve('app/features/providers/components/ProviderConnectDialog.tsx'), 'utf8');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(connect).not.toContain('navigate(');
  expect(connect).toContain('activeJob.probe_budget_currency');
  expect(costs).toContain('alsoDiscovered');
  expect(costs).toContain('refreshModels(true)');
});

it('keeps key actions and agreement edits scoped to the selected record', () => {
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  expect(keys).not.toContain('openEditKeyDialog');
  expect(keys).toContain('models?view=text&key=');
  const terms = readFileSync(resolve('app/features/provider-business/ProviderProcurementAgreements.tsx'), 'utf8');
  expect(terms).not.toContain('openEditor(existingForVendor');
  expect(terms).toContain('openEditor(row)');
});

it('uses the same legacy route evidence across model surfaces and separates quotes from verification budgets', () => {
  for (const file of ['ModelCosts','ModelDirectory']) {
    expect(readFileSync(resolve('app/features/provider-business', file + '.tsx'), 'utf8')).toContain('publishedRoute(');
  }
  const inventory = readFileSync(resolve('app/features/providers/model-inventory.ts'), 'utf8');
  expect(inventory).toContain('model.available === true');
  expect(inventory).toContain('publicIds?.includes(model.public_model_id)');
  expect(inventory).toContain('publicIds?.includes(model.alias) ? model.alias : undefined');
  expect(inventory).toContain('publishedModelId(model, publicIds)');
  expect(readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8')).toContain('encodeURIComponent(row.callableId ||');
  const add = readFileSync(resolve('app/features/provider-business/AddChannelModels.tsx'), 'utf8');
  expect(add).toContain('min_prompt_tokens');
  expect(add).toContain('perMillion');
});

it('keeps provider model recovery scoped to one alias and its original currency', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  const health = readFileSync(resolve('app/features/providers/components/ConnectionModelHealth.tsx'), 'utf8');
  expect(costs).toContain('modelAlias={health.model.model_alias}');
  expect(costs).toContain('expectedRevision={health.model.vendor_revision}');
  expect(costs).toContain('Object.hasOwn(labels, k)');
  expect(health).toContain('aliases: [modelAlias], limit: 1');
  expect(health).toContain('!canVerify || !confirmingProbe');
  expect(health).toContain('summary.currency');
  expect(health).not.toContain('formatProbeSpendUsd');
});

it('separates a key-wide expiring 429 authorization from one-time verification', () => {
  const source = readFileSync(resolve('app/features/providers/components/ConnectionModelHealth.tsx'), 'utf8');
  expect(source).toContain('authorize_rate_recovery: allow');
  expect(source).toContain('expected_version: recovery.version');
  expect(source).toContain('cap_nanos: allow ? capNanos : 0');
  expect(source).toContain('recovery.cap_nanos - recovery.allocated_nanos');
  expect(source).toContain('撤销授权');
});

it('keeps cross-currency model discovery separate from paid verification and publication', () => {
  const picker = readFileSync(resolve('app/features/provider-business/AddChannelModels.tsx'), 'utf8');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(picker).toContain('review || mismatch || incomplete');
  expect(picker).toContain('!lookup && publish');
  expect(picker).toContain('capNanos: lookup ? 0 : capNanos');
  for (const page of [picker, costs]) expect(page).toContain('<PublicQuote ');
  expect(costs).toContain('<CostDifference ');
});

it('binds key submission to the displayed destination and keeps cross-currency discovery free', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/${name}.tsx`), 'utf8');
  const keys = read('providers/components/ProvidersView');
  expect(keys).toContain('api_base: keyTarget.api_base');
  expect(keys).toContain('keyTarget.api_base}</p>');
  expect(keys).not.toContain("defaultApiBase(referenceConn?.adapter ?? 'openai')");
  expect(keys).toContain('probe_budget_cap_nanos: verifyNewKey && !reviewFirst ? capNanos : 0');
  const connect = read('providers/components/ProviderConnectDialog');
  expect(connect).toContain("reviewFirst ? 'discover_only' : intent");
  expect(connect).toContain("useState<OnboardingActionMode>('discover_only')");
  expect(connect).toContain('submitOnboarding(action)');
  expect(connect).toContain("const autoPublish = probeAuthorized && mode === 'verify_and_publish'");
  expect(read('providers/ProviderList')).toContain('const authorized = !reviewFirst && customProbeAuthorized');
  const costs = read('provider-business/ModelCosts');
  expect(costs).toContain('scopedKey && !clearScope');
  expect(costs).toContain('inventoryRows?.filter(quotedForReview)');
});

it('keeps sibling discoveries tied to their own cost, revision and verification target', () => {
  const source = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(source).toContain('primary.alsoDiscovered.push(row)');
  expect(source).toContain('owner.get(model.model_alias) === model.vendor_id');
  expect(source).toContain('model.vendor_id === recent.key');
  expect(source).toContain('vendor_revision: m.vendor_revision');
  expect(source).not.toContain('alsoDiscovered.some((other) => other.short_label === focusKey)');
});

it('keeps per-request charges visible and out of token-only pricing', () => {
  const picker = readFileSync(resolve('app/features/provider-business/AddChannelModels.tsx'), 'utf8');
  const retail = readFileSync(resolve('app/features/provider-business/upstream-pricing.ts'), 'utf8');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  for (const page of [picker, costs]) expect(page).toContain('<RequestQuote price=');
  expect(costs).toContain('!requestPrice && !m.callable_ready');
  expect(picker).toContain('每次请求');
  expect(picker).toContain('requiresRequestPricing(prices.get(m.id))');
  expect(retail).toContain('requiresRequestPricing(item)');
});

it('surfaces extra fees at selection, cost review, and single-model confirmation', () => {
  const picker = readFileSync(resolve('app/features/provider-business/AddChannelModels.tsx'), 'utf8');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(picker).toContain('extraMeters(prices.get(m.id)).length > 0');
  expect(picker).toContain('<ExtraMeterNotice price={p}');
  expect(costs).toContain('<ExtraMeterNotice price={baseline}');
  expect(costs).toContain('<ExtraMeterNotice price={verify.pricing_details');
  expect(costs).toContain('review_extra_meters');
});

it('separates provider request fees, retail fees and verification consent', () => {
  const page = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(page).toContain('purchase_request_fee_nanos: fee.toString()');
  expect(page).toContain('purchase_request_fee_nanos: sourceFee');
  expect(page).toContain('m.selling_price.request_fee_nanos');
  expect(page).toContain('busy || invalidLimit');
  expect(page).toContain('probe_bound_nanos');
});

it('keeps a purchase rate paused while the admin corrects costs after rotation', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  expect(keys).toContain('pendingModels.length > 0 || (connection.enabled && otherDisabled > 0)');
  expect(costs).toContain('setEdit(reviewRow)');
  expect(costs).toContain('activate: offer.active');
  expect(costs).toContain('Save and review');
  expect(costs).toContain('reviewRevision.current = pausedRevision && edit.offer');
  expect(costs).toContain('rate_revision: resumeOffer.revision');
});

it('retains upstream comparison and separates selection from quote approval', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/provider-business/${name}.tsx`), 'utf8');
  expect(read('ModelDirectory')).toContain("params.get('source') === 'upstream'");
  expect(read('ModelDirectory')).toContain('ChannelQuote');
  expect(read('AddChannelModels')).toContain('hiddenSelectionCount');
  expect(read('AddChannelModels')).toContain('setConfirming(true)');
  expect(read('AddChannelModels')).toContain('lookup = review || needsReview > 0');
  expect(read('ModelCosts')).toContain('Higher than current cost');
  expect(read('ModelCosts')).not.toContain('Additional discount on current cost');
});

it('offers catalog retry without treating a previous selection as a verified quote', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/provider-business/${name}.tsx`), 'utf8');
  expect(read('AddChannelModels')).toContain("t('Retry catalog', '重试读取目录')");
  expect(read('AddChannelModels')).toContain('if (changed && catalog && !catalogFailed) setSelected([])');
  expect(read('ModelCosts')).toContain('replace:true, state: { comparison }');
  expect(read('ModelDirectory')).toContain('Last reviewed · availability unconfirmed');
});

it('carries discounted source rates into precise edits and checks selling limits before submission', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain("mode === 'discount' && !exceptions.has(i + k)");
  expect(costs).toContain('const value = sourceRates[i][k]');
  expect(costs).toContain('setFeeDraft(decimal(sourceFee))');
  expect(costs).toContain('keepException(i + k)');
  expect(costs).toContain('prices.get(m.model_alias)');
  expect(costs).toContain('!aboveSale.length');
  expect(costs).toContain('inventoryRows.filter(row => row.model.upstream_model === target && row.model.vendor_id === recent.key)');
});

it('keeps the full provider model list mounted after single-model actions without hijacking the page heading or duplicating rate lines', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).not.toContain('本次验证结果');
  expect(costs).not.toContain('仅统计本次选择的模型，其他模型未计入。');
  expect(costs).not.toContain('在工作空间试用');
  expect(costs).not.toContain('高级定价与采购约定');
  expect(costs).toContain('!filterToBatch && !scope');
  expect(costs).toContain('data-highlighted=');
  expect(costs).toContain('refMatchesCost');
  expect(costs).toContain('<PageHeader');
  expect(costs).toContain('<TableSkeleton');
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  expect(keys).toContain('<PageHeader');
  expect(keys).not.toContain('border-l-2 border-amber-500');
  const admin = readFileSync(resolve('app/features/provider-business/admin.tsx'), 'utf8');
  expect(admin).toContain('emptyAnalytics');
  expect(admin).toContain('No usage or settlements yet');
  // Never regress to bare unstyled loading paragraphs across Provider surfaces or app shell Suspense.
  for (const rel of [
    'app/features/provider-business/ModelCosts.tsx',
    'app/features/provider-business/AddChannelModels.tsx',
    'app/features/provider-business/PricingCurrencyNotice.tsx',
    'app/features/provider-business/ModelDirectory.tsx',
    'app/features/provider-business/ProviderProcurementAgreements.tsx',
    'app/features/provider-business/MediaRateHistory.tsx',
    'app/features/providers/components/ProvidersView.tsx',
    'app/features/providers/components/ConnectionModelHealth.tsx',
    'app/features/providers/components/CredentialCooldown.tsx',
    'app/features/providers/components/CredentialRequestLimit.tsx',
    'app/features/providers/components/ModelMappingForm.tsx',
    'app/features/customers/detail-page.tsx',
    'app/features/customers/unit-accounts.tsx',
    'app/features/executions/components/GatewayActivity.tsx',
    'app/features/executions/components/RequestGuardrails.tsx',
    'app/features/executions/components/ActivityCharts.tsx',
    'app/features/keys/components/KeyGuardrails.tsx',
    'app/features/keys/components/KeySettingsEditor.tsx',
    'app/features/keys/components/KeyHistoryDialog.tsx',
    'app/features/keys/components/KeyPolicyHistory.tsx',
    'app/features/keys/components/KeyGuardrailHistory.tsx',
    'app/features/generations/SessionHistory.tsx',
    'app/shell/WorkspaceSwitcher.tsx',
    'app/shell/AppLayout.tsx',
  ]) {
    const src = readFileSync(resolve(rel), 'utf8');
    expect(src, rel).not.toMatch(/<p[^>]*role="status"[^>]*>\s*\{[^}]*(?:Loading|Reading|Checking|Calculating|正在读取|正在加载|正在查找|正在检查|正在核对)[^}]*\}\s*<\/p>/);
  }
  const connect = readFileSync(resolve('app/features/providers/components/ProviderConnectDialog.tsx'), 'utf8');
  expect(connect).toContain("t('Get key', '获取密钥')");
  expect(connect.indexOf('preset.website')).toBeLessThan(connect.indexOf('<details'));
  const agreements = readFileSync(resolve('app/features/provider-business/ProviderProcurementAgreements.tsx'), 'utf8');
  expect(agreements).toContain("useState<EntryMode>('discount')");
  expect(agreements).toContain('<TableSkeleton');
  const mediaHistory = readFileSync(resolve('app/features/provider-business/MediaRateHistory.tsx'), 'utf8');
  expect(mediaHistory).not.toContain('provider-empty-state');
  for (const rel of [
    'app/features/providers/components/ConnectionModelHealth.tsx',
    'app/features/providers/components/CredentialCooldown.tsx',
    'app/features/providers/components/CredentialRequestLimit.tsx',
  ]) {
    const src = readFileSync(resolve(rel), 'utf8');
    expect(src, rel).not.toMatch(/uiT\(['"]Loading…['"]\)/);
  }
});

it('keeps first-run discovery free and resumes model pricing after currency setup', () => {
  const read = (name: string) => readFileSync(resolve(`app/${name}.tsx`), 'utf8');
  expect(read('features/providers/components/ProviderConnectDialog')).toContain('activeJob?.probe_budget_authorized === false');
  expect(read('features/provider-business/ModelCosts')).toContain("t('Back to models','返回模型列表')");
  expect(read('features/provider-business/ModelCosts')).toContain('recentAction');
  expect(read('features/platform-settings/platform-currency')).toContain('notifyCurrencySaved();');
  expect(read('shell/platform-currency')).toContain("channel.postMessage('refresh')");
});

it('shows time windows and cache duration before approving channel rates', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/provider-business/${name}.tsx`), 'utf8');
  const picker = read('AddChannelModels');
  expect(picker).toContain('clockTime(rule.utc_start)');
  expect(picker).toContain('rule.utc_days');
  expect(picker).toContain("priceFor('cache_write_tokens', '1h')");
  expect(picker).toContain('rule.input_cache_write_1h');
  expect(picker).toContain("if (timedRates(price)) return");
  expect(picker).toContain("r.condition === '1h'");
  expect(picker).not.toContain("t('Conditional rate'");
  expect(picker).toContain('direct.currency === router.currency');
  expect(read('RateDifference')).toContain("skipWrite && k === 'cache_write_prompt_rate'");
  expect(read('ModelCosts')).toContain('<RateDifference');
  expect(picker).toContain('<RateDifference');
});

it('targets a unique pending provider replacement without granting authority from the URL', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/${name}.tsx`), 'utf8');
  expect(read('admin-overview/page')).toContain('replacementHref(providerSlug, job.short_label)');
  expect(read('providers/ProviderList')).toContain('replacementHref(provider.slug, waiting.length === 1');
  const keys = read('providers/components/ProvidersView');
  expect(keys).toContain('matches.length === 1 && matches[0].rotation_pending');
  expect(keys).toContain('openRotateKeyDialog(matches[0], null)');
  expect(keys).toContain('setAllowUnprovenDeactivation(false)');
  expect(keys).toContain('force: !!requestedReplacement');
});

it('separates display names, upstream replacements and price review', () => {
  const form = readFileSync(resolve('app/features/providers/components/ModelMappingForm.tsx'), 'utf8');
  expect(form).toContain('id="model-display-name"');
  expect(form).toContain('withoutName(capabilities) === withoutName(model.capabilities)');
  expect(form).toContain('!nameOnly && (changingTarget || capabilitiesChanged)');
  expect(form).toContain('model.public_model_id || model.alias');
  expect(form).toContain('confirmedTarget !== upstreamModel.trim()');
  expect(form).toContain('if (unchanged || targetNeedsReview ||');
  expect(form).toContain('disabled={disabled || unchanged || targetNeedsReview');
  expect(form).toContain('chooseTarget(model.upstream_model)');
  expect(form).toContain('originalCatalog.current = capabilities.catalog');
  expect(form).toContain('callableId || model.public_model_id || model.alias');
  expect(form).toContain('priceAtRisk && <p role="alert"');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain('input.upstream_model === editor.model.upstream_model');
  expect(costs).toContain('r.model.vendor_id === key && r.model.model_alias === alias && r.offer?.id === offerId');
  expect(costs).toContain('displayName || m.upstream_model');
});

it('keeps mixed price reviews free and follows the original selection while resolving one row', () => {
  const read = (name: string) => readFileSync(resolve(`app/features/provider-business/${name}.tsx`), 'utf8');
  const picker = read('AddChannelModels');
  expect(picker).toContain('if (!picking && needsReview > 0) setReview(true)');
  expect(picker).toContain('if (!input || !output)');
  expect(picker).toContain('needsReview = selectedRows.filter');
  expect(picker).toContain('capNanos: lookup ? 0 : capNanos');
  const costs = read('ModelCosts');
  expect(costs).toContain('recent?.key === key && models.every(id => recent.models.includes(id))');
  expect(costs).toContain('location.state?.providerPath === path');
  expect(costs).toContain('if (recent) changeQuery(e.target.value)');
  expect(costs).toContain('if (restored) keepSelection(edit.model.vendor_id');
});

it('compares configured sources with candidates using the same cost inventory and exact key scope', () => {
  const read = (file: string) => readFileSync(resolve(`app/features/${file}`), 'utf8');
  const shared = read('providers/model-inventory.ts');
  const directory = read('provider-business/ModelDirectory.tsx');
  expect(shared).toContain('!hasOffer && !m.has_text_offer && !m.owner_funded');
  expect(shared).toContain('quotes.has(provider)');
  expect(directory).toContain('awaitingInitialPrice(c, item.model');
  expect(directory).toContain('model.capabilities.catalog?.name');
  expect(directory).toContain('compare || !item.model');
  expect(directory).toContain('item.offers?.get(model.alias)');
  expect(directory).toContain("search.set('scope', '1')");
  expect(directory).toContain('sameCurrency ?');
  expect(directory).toContain('interrupted && !interrupted.catalogFailed');
  expect(directory).toContain('await comparisonCatalog(token, key, controller.signal)');
});

it('keeps free discovery and the first pricing decision scoped to the selected credential and model', () => {
  const read = (file: string) => readFileSync(resolve(`app/features/${file}.tsx`), 'utf8');
  const connect = read('providers/components/ProviderConnectDialog');
  expect(connect).toContain('row.vendor_id === vendorId');
  expect(connect).toContain('encodeURIComponent(row.model_alias)');
  expect(connect).not.toContain('continueVerification(');
  expect(connect).toContain("setIntent('discover_only')");
  expect(read('providers/ProviderList')).toContain('profileOnly');
  expect(read('provider-business/ModelDirectory')).toContain("search.set('model', model.alias)");
  expect(read('provider-business/ModelCosts')).toContain('!exactAlias || model.model_alias === exactAlias');
});

it('keeps reference prices visible without asking for another import after provider lookup', () => {
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(costs).toContain('<PublicQuote model={previewModel} imported />');
  expect(costs).toContain('<PublicQuote model={row.referenceOnly} imported />');
  expect(costs).toContain('setEdit({model: lookup, referenceOnly:');
  expect(costs).toContain('setPreview({target: lookup, failed: true})');
  expect(costs).toContain('if (matches.length !== 1) {\n        setPreview({ target: lookup, model: undefined });');
  expect(costs).toContain('setVerify(null);\n      setPreview(undefined);\n      setEdit({');
  const directory = readFileSync(resolve('app/features/provider-business/ModelDirectory.tsx'), 'utf8');
  expect(directory).toContain("variant={discover ? 'secondary' : 'outline'}");
  expect(directory).toContain(".filter((which) => which === 'all' || counts(which) > 0 || filter === which)");
  expect(directory).toContain('<Empty className="min-h-40 bg-transparent py-10">');
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  expect(keys).toContain('const hasIsolated = isReady && (effectiveIsolatedCount > 0 || isUpstreamIsolated);');
  expect(keys).toContain('const hasPending = pendingModels.length > 0 || (connection.enabled && otherDisabled > 0);');
  expect(keys).toContain('const sharedEndpoint = connections.length > 1');
  expect(keys).toContain('connections.length > 3 || keyFilter.trim().length > 0');
  const providerList = readFileSync(resolve('app/features/providers/ProviderList.tsx'), 'utf8');
  expect(providerList).toContain('{!availability.usable && (');
  const admin = readFileSync(resolve('app/features/provider-business/admin.tsx'), 'utf8');
  expect(admin).toContain('{(!emptyAnalytics || period !== 90) && (');
  expect(admin).not.toContain('showEmptyBreakdowns');
  const settings = readFileSync(resolve('app/features/provider-business/ProviderSettings.tsx'), 'utf8');
  expect(settings).not.toContain('Manage keys');
  expect(costs).toContain('!focusKey && new Set(filtered.map(r => r.model.vendor_id)).size > 1');
  expect(costs).toContain("import { formatRateMoney as money } from '@/lib/money'");
  expect(costs).toContain("t('Advanced billing', '高级计费项')");
  expect(costs).toContain('const refExceedsCost = Boolean(');
  const cooldown = readFileSync(resolve('app/features/providers/components/CredentialCooldown.tsx'), 'utf8');
  expect(cooldown).toContain('(state.active || state.qualifying_failures > 0)');
  const health = readFileSync(resolve('app/features/providers/components/ConnectionModelHealth.tsx'), 'utf8');
  expect(health).toContain('if (!active && !editing && !failed)');
});

it('separates paused replacement prices from unrelated models and targets a single review', () => {
  const keys = readFileSync(resolve('app/features/providers/components/ProvidersView.tsx'), 'utf8');
  const costs = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
  expect(keys).toContain('pauseImpact?.vendor_revision === impactRevision');
  expect(keys).toContain('unproven_account_deactivated_offers');
  expect(keys).toContain('disabledModels.filter(m => pausedAliases.includes(m.model_alias))');
  expect(keys).toContain('&review=paused');
  expect(costs).toContain("next.delete('review')");
  expect(costs).toContain('r.offer.id === offerId');
  expect(costs).toContain('(inventoryRows?.length ?? 0) - ready - off.size');
  expect(costs).toContain('const sourceOff = off.has(row);');
  expect(costs).toContain('r.model.vendor_id === key && r.model.model_alias === alias');
});

it('makes entity and primary-action rows clickable through the shared row navigation guard without title hover underlines', () => {
  const helper = readFileSync(resolve('app/lib/interactive-row.ts'), 'utf8');
  expect(helper).toContain('export function shouldIgnoreRowNavigation');
  for (const rel of [
    'app/features/customers/customer-directory.tsx',
    'app/features/providers/ProviderList.tsx',
    'app/features/providers/components/ProvidersView.tsx',
    'app/features/provider-business/ModelCosts.tsx',
    'app/features/provider-business/ModelDirectory.tsx',
    'app/features/provider-business/ProviderProcurementAgreements.tsx',
    'app/features/activity/global-page.tsx',
    'app/features/models/components/ModelTable.tsx',
  ]) {
    const src = readFileSync(resolve(rel), 'utf8');
    expect(src).toContain("from '@/lib/interactive-row'");
    expect(src).toContain('shouldIgnoreRowNavigation(event)');
    expect(src).not.toContain('group-hover/row:underline');
    if (rel !== 'app/features/models/components/ModelTable.tsx') {
      expect(src).toContain('cursor-pointer');
    }
  }
  const providerList = readFileSync(resolve('app/features/providers/ProviderList.tsx'), 'utf8');
  expect(providerList).toContain('grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3');
  expect(providerList).not.toContain('font-medium text-foreground group-hover');
  expect(providerList).not.toContain('font-medium text-foreground hover:underline');
  const directory = readFileSync(resolve('app/features/provider-business/ModelDirectory.tsx'), 'utf8');
  expect(directory).toContain('grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3');
  const customers = readFileSync(resolve('app/features/customers/customer-directory.tsx'), 'utf8');
  expect(customers).not.toContain('font-medium text-foreground hover:underline');
  const activity = readFileSync(resolve('app/features/activity/global-page.tsx'), 'utf8');
  expect(activity).not.toContain('className="font-medium hover:underline" aria-label=');
  const modelTable = readFileSync(resolve('app/features/models/components/ModelTable.tsx'), 'utf8');
  expect(modelTable).not.toContain('models-card-title text-foreground hover:underline');
  const modelsCss = readFileSync(resolve('app/features/models/models.css'), 'utf8');
  expect(modelsCss).not.toContain('.models-card-title:hover');
  const card = readFileSync(resolve('app/components/ui/card.tsx'), 'utf8');
  expect(card).toContain('border border-border/80 bg-card');
  const surfacesCss = readFileSync(resolve('app/styles/surfaces.css'), 'utf8');
  expect(surfacesCss).not.toContain('.app-shell [data-slot="card"]');
  const alert = readFileSync(resolve('app/components/ui/alert.tsx'), 'utf8');
  expect(alert).not.toContain('line-clamp-1');
  const skeleton = readFileSync(resolve('app/components/ui/skeleton.tsx'), 'utf8');
  expect(skeleton).toContain('bg-foreground/[0.08] dark:bg-foreground/[0.11]');
});

describe('Provider price sources', () => {
  it('keeps Google image references out of the text verification form', () => {
    const source = readFileSync(resolve('app/features/provider-business/ModelCosts.tsx'), 'utf8');
    const review = source.indexOf('<PriceReference showMissing');
    expect(review).toBeGreaterThan(0);
    expect(review).toBeLessThan(source.indexOf('<PriceReference token='));
    expect(source.slice(review, source.indexOf('</Dialog>', review))).not.toContain('save(');
  });
  it('requires explicit selection and versioned procurement writes for price changes', () => {
    const batch = readFileSync(resolve('app/features/provider-business/BatchCosts.tsx'), 'utf8');
    expect(batch).toContain('data.revision !== revision');
    expect(batch).toContain('expected_revision: o.revision');
    expect(batch).toContain('activate: o.active');
    expect(batch).toContain('!selected.has(o.id)');
    expect(batch).toContain('hasStaleOverride(');
    expect(batch).toContain('hasRequestFeeRate(');
    expect(batch).toContain('isMultimodalQuote(');
    expect(batch).toContain('fetchAllStandardPrices(');
    expect(batch).toContain('fetchActivePromotions(');
    expect(batch).toContain('writeMayHaveCommitted(');
    expect(batch).toContain('<ListRowsSkeleton');
    expect(batch).toContain("state: 'saved'");
    expect(batch).toContain("state: 'unconfirmed'");
    expect(batch).toContain("state: 'not_run'");
    expect(batch).not.toContain('/retail-pricing');
  });
  it('keeps price estimates out of offer and retail writes', () => {
    const source = readFileSync(resolve('app/features/provider-business/PriceSource.tsx'), 'utf8');
    expect(source).toContain('<DropdownMenuItem');
    expect(source).toContain("['api', 'doc']");
    expect(source).toContain('rule?.currency');
    expect(source).toContain('fixedRate(rate, rule) ?? discounted(');
    expect(source).toContain('export function hasStaleOverride(');
    expect(source).toContain('export function hasRequestFeeRate(');
    expect(source).toContain('export function isMultimodalQuote(');
    expect(source).toContain('POLL_RETRY_DELAYS_MS');
    expect(source).toContain("t('Resume checking', '恢复检查')");
    expect(source).not.toMatch(/\/(offers|agreements|retail-pricing)\b|localStorage/);
  });
});

it('applies theme-adaptive logo swirl watermarks to gray background canvases while keeping elevated work sheets and print output clean', () => {
  const motif = readFileSync(resolve(process.cwd(), 'app/assets/canvas-swirl-motif.svg'), 'utf8');
  expect(motif).toContain('id="niu-blades"');
  expect(motif).toContain('viewBox="73.5 57.5 1120 1120"');
  expect(motif).not.toContain('scale(');
  expect(motif.match(/<path\b/g)).toHaveLength(7);
  expect(motif).toContain('fill="#000000"');
  expect(motif).not.toMatch(/\bstroke\b|<(?:(?:radial|linear)Gradient|mask|circle|rect|line|use|style)\b|fill="none"/i);

  const foundation = readFileSync(resolve(process.cwd(), 'app/styles/foundation.css'), 'utf8');
  const shell = readFileSync(resolve(process.cwd(), 'app/styles/shell.css'), 'utf8');
  const surfaces = readFileSync(resolve(process.cwd(), 'app/styles/surfaces.css'), 'utf8');
  const models = readFileSync(resolve(process.cwd(), 'app/features/models/models.css'), 'utf8');

  expect(foundation).toContain('--canvas-motif-ink: color-mix(in srgb, var(--foreground)');
  expect(foundation).toContain('--canvas-motif-ink-secondary: color-mix(in srgb, var(--foreground)');
  expect(foundation).toContain('--canvas-motif-ink-subtle: color-mix(in srgb, var(--foreground)');
  expect(foundation).toContain('@media not print');
  expect(foundation).toContain('.app-shell .route-error::before, .app-shell .route-error::after { content: none; }');

  expect(foundation).toContain(':is(.dashboard-login, .route-loading, .route-error)::before');
  expect(foundation).toContain("mask: url('../assets/canvas-swirl-motif.svg') center / contain no-repeat");
  expect(foundation).toContain('width: clamp(760px, 100vw, 1680px)');
  expect(foundation).toContain('width: 164vw');
  expect(shell).not.toContain('canvas-swirl-motif.svg');

  expect(surfaces).toContain('@media not print');
  expect(surfaces).toContain('.app-shell > [data-slot="sidebar"] [data-slot="sidebar-inner"]::before');
  expect(surfaces).toContain('  .niu-workspace-sidebar-mobile::before {');
  expect(surfaces).not.toContain('[data-slot="sheet-content"].niu-workspace-sidebar-mobile');
  expect(surfaces).toContain("mask-image: url('../assets/canvas-swirl-motif.svg')");

  expect(models).toContain('@media not print');
  expect(models).toContain('.public-models-shell::before');
  expect(models).toContain("mask-image: url('../../assets/canvas-swirl-motif.svg')");
});

describe('Commercial surfaces', () => {
  it('uses the configured name in each document and locale', () => {
    for (const document of [privacyPolicy, serviceTerms]) {
      for (const [zh, name] of [[true, '北岸工作室'], [false, 'North Shore Studio']] as const) {
        const text = document(name, zh).flat().join('\n');
        expect(text).toContain(name);
        expect(text).not.toMatch(/牛元公司|Niu Ltd\./);
      }
    }
    expect(policyUrl('https://legal.example/terms')).toBe('https://legal.example/terms');
    for (const url of ['javascript:alert(1)', 'http://legal.example', 'https://guest@legal.example', 'https:///terms']) {
      expect(policyUrl(url)).toBe('');
    }
  });

  it('separates explicit zeros, inherited rates and incomplete prices', () => {
    const rates = { prompt_rate: '107', completion_rate: '215', cached_prompt_rate_source: 'inherits_prompt' } as const;
    expect(customerRate(rates, 'cached_prompt_rate')).toEqual({ amount: '107', inherited: 'input' });
    expect(customerRate({ ...rates, cached_prompt_rate: '0' }, 'cached_prompt_rate')).toEqual({ amount: '0', inherited: null });
    expect(customerRate(rates, 'cache_write_prompt_rate').amount).toBeNull();
    const free = {
      ...rates, prompt_rate: '0', completion_rate: '0', currency: 'USD', unit: 'nanounits_per_million_tokens',
      reasoning_completion_rate_source: 'inherits_completion', cache_write_prompt_rate_source: 'inherits_prompt',
      minimum_charge_nanos: '0', request_fee_nanos: '0',
    } as const;
    expect(isFreeTariff(free)).toBe(true);
    expect(isFreeTariff({ ...free, request_fee_nanos: '1' })).toBe(false);
    expect(isFreeTariff({ ...free, cached_prompt_rate_source: undefined })).toBe(false);
    expect(isFreeTariff({ ...free, context_tiers: [{ ...rates, minimum_input_tokens: '2048' }] })).toBe(false);
  });
});
