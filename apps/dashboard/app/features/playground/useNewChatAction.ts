import { useEffect, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';

type DraftControl = { ready: boolean; startFreshDraft: () => void };
type SavedKey = { id: string; slug?: string | null };

/**
 * BC1 (.138, 374–375): Explicit "New chat" opens a fresh empty editor while
 * preserving ALL existing unsent drafts on the server — NEVER writes an empty draft.
 */
export function useNewChatAction(
  requested: boolean,
  draft: DraftControl,
  keys: SavedKey[],
  reset: () => void,
) {
  const location = useLocation();
  const navigate = useNavigate();
  const [initialized, setInitialized] = useState(false);
  const resetRef = useRef(reset);
  const freshRef = useRef(draft.startFreshDraft);
  resetRef.current = reset;
  freshRef.current = draft.startFreshDraft;

  useEffect(() => {
    if (!requested) {
      setInitialized(false);
      return;
    }
    if (initialized) return;
    resetRef.current();
    freshRef.current();
    setInitialized(true);
  }, [requested, initialized]);

  useEffect(() => {
    if (!requested || !initialized || !draft.ready) return;
    const params = new URLSearchParams(location.search);
    params.delete('new');
    params.delete('session');
    const key = keys.find(item => item.id === params.get('key') || item.slug === params.get('key'));
    if (key?.slug) params.set('key', key.slug);
    const query = params.toString();
    const basePath = location.pathname.startsWith('/generations/') ? '/generations' : location.pathname;
    navigate(`${basePath}${query ? `?${query}` : ''}${location.hash}`, { replace: true });
  }, [requested, initialized, draft.ready, location.pathname, location.search, location.hash, navigate, keys]);
}
