/**
 * Centralized modal-aware focus-return coordinator (A1 .97).
 *
 * Guarantees:
 * - A newly opened dialog owns focus exclusively: `notifyModalOpened()` bumps a
 *   monotonic modal epoch and cancels every pending asynchronous focus-return
 *   callback scheduled by an earlier closing dialog.
 * - Background focus-return callbacks NEVER focus a background trigger or row
 *   while any dialog/alertdialog is mounted and open (`hasOpenModal()`), or
 *   after a newer dialog has opened (`epoch !== modalEpoch`).
 * - When no newer dialog opens, closing a dialog returns focus cleanly to the
 *   current trigger (or duplicate target row) without leaking focus to `BODY`.
 */

let modalEpoch = 0;
let pendingFrameId: number | null = null;
let pendingTimerId: ReturnType<typeof setTimeout> | null = null;

const OPEN_MODAL_SELECTOR =
  '[data-slot="dialog-content"]:not([data-state="closed"]), ' +
  '[role="dialog"]:not([data-state="closed"]), ' +
  '[role="alertdialog"]:not([data-state="closed"])';

export function cancelPendingFocusReturn(): void {
  if (pendingFrameId !== null && typeof window !== 'undefined') {
    window.cancelAnimationFrame(pendingFrameId);
    pendingFrameId = null;
  }
  if (pendingTimerId !== null && typeof window !== 'undefined') {
    window.clearTimeout(pendingTimerId);
    pendingTimerId = null;
  }
}

export function notifyModalOpened(): number {
  modalEpoch += 1;
  cancelPendingFocusReturn();
  return modalEpoch;
}

export function currentModalEpoch(): number {
  return modalEpoch;
}

export function hasOpenModal(): boolean {
  if (typeof document === 'undefined') return false;
  return document.querySelector(OPEN_MODAL_SELECTOR) !== null;
}

export function isInsideOpenModal(node: Element | null | undefined): boolean {
  if (!node || typeof node.closest !== 'function') return false;
  return node.closest(OPEN_MODAL_SELECTOR) !== null;
}

function isFocusableCandidate(el: HTMLElement | null | undefined): el is HTMLElement {
  if (!el || !el.isConnected) return false;
  if (typeof el.matches === 'function' && el.matches(':disabled')) return false;
  if (el.getAttribute('aria-disabled') === 'true') return false;
  return true;
}

export interface SafeFocusReturnOptions {
  /** Scroll the target into view before focusing (e.g., duplicate highlight row). */
  scrollIntoView?: boolean;
  /** Prevent scrolling when returning focus to an in-view trigger. */
  preventScroll?: boolean;
}

/**
 * Schedule a single-frame, modal-epoch-guarded focus return.
 *
 * Cancels any previously scheduled focus return so older closing dialogs can
 * never race with a newly opened dialog or a newer focus target.
 */
export function scheduleSafeFocusReturn(
  resolveTarget: () => HTMLElement | null | undefined,
  options: SafeFocusReturnOptions = {},
): () => void {
  cancelPendingFocusReturn();
  if (typeof window === 'undefined') return () => {};
  const capturedEpoch = modalEpoch;
  const run = () => {
    pendingFrameId = null;
    if (capturedEpoch !== modalEpoch || hasOpenModal()) return;
    if (isInsideOpenModal(document.activeElement)) return;
    const target = resolveTarget();
    if (!isFocusableCandidate(target)) return;
    if (options.scrollIntoView) {
      target.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
    }
    target.focus({ preventScroll: options.preventScroll ?? !options.scrollIntoView });
  };
  pendingFrameId = window.requestAnimationFrame(run);
  return () => {
    if (capturedEpoch === modalEpoch) {
      cancelPendingFocusReturn();
    }
  };
}

/**
 * Use inside Radix `DialogContent`'s `onCloseAutoFocus` handler.
 *
 * If another dialog is already open (rapid close -> open), does nothing so the
 * new dialog keeps exclusive focus. Otherwise returns focus immediately when
 * the target is already mounted, or schedules one guarded frame if the page is
 * re-rendering after a mutation.
 */
export function applyFocusReturnOnClose(
  event: Event,
  resolveTarget: () => HTMLElement | null | undefined,
  options: SafeFocusReturnOptions = {},
): void {
  if (hasOpenModal() || isInsideOpenModal(document.activeElement)) {
    event.preventDefault();
    cancelPendingFocusReturn();
    return;
  }
  event.preventDefault();
  const immediate = resolveTarget();
  if (isFocusableCandidate(immediate)) {
    cancelPendingFocusReturn();
    if (options.scrollIntoView) {
      immediate.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
    }
    immediate.focus({ preventScroll: options.preventScroll ?? !options.scrollIntoView });
    return;
  }
  scheduleSafeFocusReturn(resolveTarget, options);
}
