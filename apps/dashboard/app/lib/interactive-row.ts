import type { MouseEvent } from 'react';

const INTERACTIVE_ROW_TARGET =
  'a, button, input, textarea, select, label, summary, details, [role="button"], [role="link"], [role="menuitem"], [role="menuitemradio"], [role="menu"], [role="checkbox"], [role="switch"], [data-slot="dropdown-menu-trigger"]';

/**
 * Shared guard for clickable list/table rows so clicking the row surface or
 * title triggers its primary navigation/action while nested controls,
 * modifier-clicks, and text selection behave natively.
 */
export function shouldIgnoreRowNavigation(event: MouseEvent<HTMLElement>): boolean {
  if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return true;
  if (typeof window !== 'undefined' && window.getSelection()?.toString()) return true;
  const target = event.target as HTMLElement | null;
  return Boolean(target?.closest(INTERACTIVE_ROW_TARGET));
}
