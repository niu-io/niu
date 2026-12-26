import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import adminNavigation from '@/shell/admin-navigation.ts?raw';
import appNavigation from '@/shell/navigation.ts?raw';
import providerMark from '@/features/providers/components/ProviderMark.tsx?raw';
import settingsNavigation from '@/features/account/settings-navigation.tsx?raw';
import settingsShell from '@/features/account/settings-shell.tsx?raw';
import accountProfile from '@/features/account/AccountProfile.tsx?raw';
import passwordSettings from '@/features/account/PasswordSettings.tsx?raw';
import organizationSettings from '@/features/organization/settings-section.tsx?raw';
import localeMessages from '@/shell/locale-messages.ts?raw';
import modelTable from '@/features/models/components/ModelTable.tsx?raw';
import settingsDialog from '@/features/account/settings-dialog.tsx?raw';
import operatorsView from '@/features/operators/components/OperatorsView.tsx?raw';
import operatorDirectory from '@/features/operators/components/OperatorDirectory.tsx?raw';
import keysView from '@/features/keys/components/KeysView.tsx?raw';
import accountBilling from '@/features/billing/AccountBilling.tsx?raw';
import overviewQuickStart from '@/features/overview/components/OverviewQuickStart.tsx?raw';

describe('Concise Chinese product labels', () => {
  it('uses short nouns in Settings navigation', () => {
    expect(settingsNavigation).toContain("t('Appearance', '外观')");
    expect(settingsNavigation).toContain("t('Members', '成员')");
    expect(settingsNavigation).toContain("t('Credits', '额度')");
    expect(settingsNavigation).toContain("t('About Niu', '关于')");
    for (const verbose of ['外观与语言', '成员管理', '额度与充值', '关于牛元']) {
      expect(settingsNavigation).not.toContain(verbose);
    }
  });

  it('keeps account and password actions to short verbs', () => {
    expect(accountProfile).toContain("t('Change photo', '更换')");
    expect(accountProfile).toContain("t('Display name', '名称')");
    expect(accountProfile).toContain("t('Save changes', '保存')");
    expect(passwordSettings).toContain("t('Update password', '更新')");
    expect(passwordSettings).toContain("t('Confirm new password', '确认密码')");
    expect(passwordSettings).not.toContain("t('Change password', '修改密码')}</Button>");
  });

  it('keeps appearance, billing, and About labels short', () => {
    expect(settingsShell).toContain("t('Language', '语言')");
    expect(settingsShell).toContain("t('Release notes', '发布说明')");
    expect(settingsShell).toContain("t('Report an issue', '反馈')");
    expect(settingsShell).not.toContain('额度与充值');
    expect(settingsShell).not.toContain('版本发布说明');
    expect(settingsShell).not.toContain('反馈问题');
  });

  it('uses short organization labels', () => {
    expect(organizationSettings).toContain("t('General', '常规')");
    expect(organizationSettings).toContain("t('Join with token', '令牌加入')");
    expect(organizationSettings).toContain("t('Member access token', '访问令牌')");
    expect(organizationSettings).not.toContain('加入已有组织');
    expect(organizationSettings).not.toContain('使用令牌加入');
  });

  it('keeps explanatory billing labels complete', () => {
    expect(accountBilling).toContain('可用余额');
    expect(accountBilling).toContain('账面余额');
    expect(accountBilling).toContain('请求预留');
    expect(accountBilling).toContain('已关闭');
  });

  it('keeps the redesigned Settings frame stable and grouped', () => {
    expect(settingsDialog).toContain('h-[min(760px,calc(100dvh-2rem))]');
    expect(settingsDialog).toContain('settings-content-actions');
    expect(settingsDialog).toContain('<DialogHeader className="sr-only">');
    expect(settingsDialog).not.toContain('settings-content-toolbar');
    expect(settingsDialog).not.toContain('settings-content-lead');
    expect(settingsDialog).toContain('<h2 className="sr-only">{selected?.label}</h2>');
    expect(settingsDialog).not.toContain('<h2 className="text-lg font-semibold">');
    expect(settingsShell).toContain('settings-section');
    expect(settingsShell).toContain('settings-about-summary');
    expect(settingsShell).toContain('settings-about-hero');
    expect(settingsShell).toContain('settings-about-resources');
    expect(settingsShell).not.toContain('settings-about-facts');
    expect(settingsShell).toContain('settings-about-legal');
    expect(settingsShell.match(/许可证/g)?.length).toBe(1);
  });

  it('keeps member search and the model trial action in their intended toolbars', () => {
    expect(operatorsView).toContain('Search members');
    expect(operatorsView).toContain('memberSearch');
    expect(operatorDirectory).not.toContain('PopoverTrigger');
    expect(modelTable).toContain('models-card-try');
    expect(modelTable).not.toContain('ArrowUpRight');
    expect(modelTable).not.toContain('ArrowRight');
    expect(modelTable).not.toContain('variant="link" className="h-auto p-0 text-xs');
  });

  it('keeps arrows out of button labels', () => {
    expect(settingsShell).not.toContain('IconExternalLink');
    expect(overviewQuickStart).not.toContain('IconArrowUpRight');
    expect(overviewQuickStart).not.toContain('IconArrowRight');
  });

  it('keeps the key directory as a readable list without a fixed table', () => {
    expect(keysView).toContain('<ul className="key-rows">');
    expect(keysView).toContain('className="key-row-facts"');
    expect(keysView).not.toContain('key-table');
  });

  it('renders the model trial action as 试用', () => {
    expect(localeMessages).toContain('"Try": "试用"');
    expect(localeMessages).toContain('"Try chat": "试用对话"');
    expect(localeMessages).toContain('"Try video": "试用视频"');
    expect(localeMessages).toContain('"Open Generations": "打开生成"');
    expect(localeMessages).not.toContain('打开多模态生成');
    expect(modelTable).toContain('uiT("Try chat")');
    expect(modelTable).toContain('uiT("Try video")');
    expect(modelTable).not.toContain('uiT("Open Generations")');
    expect(modelTable).not.toContain('uiT("Try in Chat")');
    expect(keysView).toContain('uiT("Open Generations", "试用")');
  });

  it('localizes all Chinese UI references to Provider as 供应商 with zero untranslated leaks', () => {
    expect(localeMessages).toContain('"Add Provider": "添加供应商"');
    expect(localeMessages).toContain('"Configured Providers": "已配置的供应商"');
    expect(localeMessages).toContain('"Available Providers": "可接入的供应商"');
    expect(localeMessages).toContain('"Delete Provider": "删除供应商"');

    // Every Chinese translation value in locale-messages.ts must avoid untranslated "Provider".
    const providerLeakInValue = /^\s*"(?:\\.|[^"\\])*"\s*:\s*"((?:\\.|[^"\\])*)"/gm;
    const leakedLocaleValues: string[] = [];
    for (const match of localeMessages.matchAll(providerLeakInValue)) {
      const value = match[1];
      if (/\bproviders?\b/i.test(value)) {
        leakedLocaleValues.push(value);
      }
    }
    expect(leakedLocaleValues).toEqual([]);

    // Inline Chinese string literals across apps/dashboard/app/**/*.ts(x) must also avoid "Provider".
    const appDir = path.resolve(process.cwd(), 'app');
    const cjkPattern = /[\u4e00-\u9fff]/;
    const providerWord = /\bproviders?\b/i;
    const inlineLeaks: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          walk(fullPath);
          continue;
        }
        if (!/\.(ts|tsx)$/.test(entry.name) || entry.name === 'locale-messages.ts') continue;
        const source = fs.readFileSync(fullPath, 'utf8');
        for (const m of source.matchAll(/(['"`])((?:\\.|(?!\1).)*)\1/g)) {
          const literal = m[2];
          if (cjkPattern.test(literal) && providerWord.test(literal)) {
            inlineLeaks.push(`${path.relative(appDir, fullPath)}: ${literal}`);
          }
        }
      }
    };
    walk(appDir);
    expect(inlineLeaks).toEqual([]);
  });

  it('uses infrastructure iconography (IconServer2) instead of plug/connector icons for Providers', () => {
    expect(adminNavigation).toContain('IconServer2');
    expect(appNavigation).toContain('IconServer2');
    expect(providerMark).toContain('IconServer2');

    const appDir = path.resolve(process.cwd(), 'app');
    const plugMatches: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          walk(fullPath);
          continue;
        }
        if (!/\.(ts|tsx)$/.test(entry.name)) continue;
        const source = fs.readFileSync(fullPath, 'utf8');
        if (/\bIconPlug(?:Connected)?\b/.test(source)) {
          plugMatches.push(path.relative(appDir, fullPath));
        }
      }
    };
    walk(appDir);
    expect(plugMatches).toEqual([]);
  });

  it('never leaks engineering transaction jargon (单事务 / 原子创建 / 原子切换 / atomically) into user-facing UI copy', () => {
    const forbidden = [/单事务/, /原子创建/, /原子回滚/, /原子切换/, /\batomically\b/i];
    const filesToCheck = [
      'features/customers/create-company.tsx',
      'features/providers/components/ProvidersView.tsx',
      'features/providers/components/ProviderEditor.tsx',
      'features/admin-overview/page.tsx',
      'features/providers/ProviderList.tsx',
    ];
    const appDir = path.resolve(process.cwd(), 'app');
    const leaks: string[] = [];
    for (const rel of filesToCheck) {
      const source = fs.readFileSync(path.join(appDir, rel), 'utf8');
      for (const m of source.matchAll(/(['"`])((?:\\.|(?!\1).)*)\1/g)) {
        const literal = m[2];
        if (forbidden.some(re => re.test(literal))) {
          leaks.push(`${rel}: ${literal}`);
        }
      }
    }
    expect(leaks).toEqual([]);
  });
});
