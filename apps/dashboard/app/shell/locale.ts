import { useCallback, useEffect, useMemo, useState } from 'react';

export type Locale = 'en' | 'zh-CN';

const STORAGE_KEY = 'niu-dashboard-locale';
const EMPTY_MESSAGES: Readonly<Record<string, string>> = Object.freeze({});

export function normalizeLocale(value: unknown): Locale | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim().toLowerCase();
  if (trimmed === 'zh-cn' || trimmed === 'zh' || trimmed.startsWith('zh-')) return 'zh-CN';
  if (trimmed === 'en' || trimmed.startsWith('en-')) return 'en';
  return null;
}

export function detectBrowserLocale(): Locale {
  try {
    if (typeof navigator !== 'undefined') {
      const candidates = Array.isArray(navigator.languages) && navigator.languages.length > 0
        ? navigator.languages
        : [navigator.language];
      for (const candidate of candidates) {
        const resolved = normalizeLocale(candidate);
        if (resolved) return resolved;
      }
    }
  } catch {
    /* Navigator is optional in non-browser environments. */
  }
  return 'en';
}

export function readLocale(): Locale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    const normalized = normalizeLocale(saved);
    if (normalized) return normalized;
  } catch {
    /* Storage may be unavailable. */
  }
  return detectBrowserLocale();
}

export function applyLocale(locale: Locale) {
  if (typeof document === 'undefined') return;
  document.documentElement.lang = locale;
  document.documentElement.dataset.locale = locale;
}

export function saveLocale(locale: Locale) {
  try {
    localStorage.setItem(STORAGE_KEY, locale);
  } catch {
    /* Keep the current session usable without storage. */
  }
  applyLocale(locale);
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent('niu-locale-change', { detail: { locale } }));
    window.dispatchEvent(new CustomEvent('niu:locale', { detail: locale }));
  }
}

export function subscribeLocale(onChange: () => void) {
  const storageChanged = (event: StorageEvent) => {
    if (event.key === STORAGE_KEY || event.key === null) onChange();
  };
  window.addEventListener('storage', storageChanged);
  window.addEventListener('niu-locale-change', onChange);
  return () => {
    window.removeEventListener('storage', storageChanged);
    window.removeEventListener('niu-locale-change', onChange);
  };
}

export const LOCALE_LABELS: Record<Locale, string> = {
  en: 'English',
  'zh-CN': '简体中文',
};

export function formatLocalizedMessage(pattern: string, values: readonly unknown[], locale: Locale, messages: Readonly<Record<string, string>> = {}): string {
  const message = locale === 'zh-CN' ? messages[pattern] ?? pattern : pattern;
  return message.replace(/\{(\d+)\}/g, (placeholder, index: string) => Number(index) < values.length ? String(values[Number(index)] ?? '') : placeholder);
}

export function useLocale(messages: Readonly<Record<string, string>> = EMPTY_MESSAGES) {
  // Read saved localStorage locale synchronously when present so SPA routes do not flash English.
  // When no saved preference exists, start with 'en' to match public SSR output and sync in useEffect.
  const [locale, setLocaleState] = useState<Locale>(() => {
    try {
      const saved = typeof localStorage !== 'undefined' ? localStorage.getItem(STORAGE_KEY) : null;
      return normalizeLocale(saved) ?? 'en';
    } catch {
      return 'en';
    }
  });
  useEffect(() => {
    const sync = () => {
      const current = readLocale();
      setLocaleState(current);
      applyLocale(current);
    };
    sync();
    return subscribeLocale(sync);
  }, []);
  const isZh = locale === 'zh-CN';
  const format = useCallback(
    (pattern: string, values: readonly unknown[]) =>
      formatLocalizedMessage(pattern, values, locale, messages),
    [locale, messages],
  );
  const setLocale = useCallback((next: Locale) => {
    setLocaleState(next);
    saveLocale(next);
  }, []);
  const t = useCallback(
    <T,>(enText: T, zhText?: T): T =>
      isZh
        ? (zhText ?? (typeof enText === 'string' ? (messages[enText] as T) : undefined) ?? enText)
        : enText,
    [isZh, messages],
  );
  return useMemo(
    () => ({
      locale,
      isZh,
      format,
      setLocale,
      t,
    }),
    [locale, isZh, format, setLocale, t],
  );
}
