/** Keep authentication destinations within this dashboard's origin and base. */
export function safeLoginReturn(value: unknown, basePrefix = ''): string | null {
  if (typeof value !== 'string' || !value.startsWith('/') || value.startsWith('//') || /[\\\u0000-\u0020\u007f]/.test(value)) return null;
  try {
    const parsed = new URL(value, 'http://niu.invalid');
    if (parsed.origin !== 'http://niu.invalid') return null;
    const pathname = parsed.pathname;
    if (basePrefix && !pathname.startsWith(`${basePrefix}/`)) return null;
    const route = basePrefix ? pathname.slice(basePrefix.length) : pathname;
    if (/^\/(?:login|setup)(?:\/|$)/.test(route)) return null;
    return pathname + parsed.search + parsed.hash;
  } catch { return null; }
}

export function authJourneyHref(path: '/login' | '/register' | '/reset-password', returnTo: string | null, email = '') {
  const params = new URLSearchParams();
  if (email.trim()) params.set('email', email.trim());
  const destination = safeLoginReturn(returnTo);
  if (destination && destination !== '/workspaces/default/') params.set('returnTo', destination);
  return params.size ? `${path}?${params}` : path;
}
