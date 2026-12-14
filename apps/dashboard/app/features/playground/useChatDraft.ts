import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { useEffect, useRef, useState } from 'react';
import { peekQuery, primeQuery } from '@/lib/query-cache';

export type ChatDraft = {
  keyId?: string;
  sessionId: string | null;
  prompt: string;
  models: string[];
  attachments: Array<{ name: string; type: string; content: string }>;
  settings: {
    systemPrompt: string;
    maxTokens: number | null;
    temperature: number;
    logPayloads: boolean;
  };
};

export type SavedChatDraft = {
  id: string;
  reference?: string;
  session_id: string | null;
  payload: ChatDraft;
  revision: number;
  created_at: string;
  updated_at: string;
  expires_at: string;
};

/** Durable readable draft references safe for product URLs (never internal UUIDs). */
export function isReadableDraftReference(value: string | null | undefined): value is string {
  return typeof value === 'string' && /^draft-[1-9][0-9]{0,18}$/.test(value.trim());
}

export type ChatDraftListSnapshot = {
  drafts: SavedChatDraft[];
};

export type ChatDraftTicket = {
  id: string;
  revision: number;
};

type DraftState = {
  ready: boolean;
  saving: boolean;
  saved: boolean;
  offlinePending: boolean;
  loadFailed: boolean;
  error: string;
  conflict: boolean;
  activeDraftId: string | null;
  activeDraftReference: string | null;
  activeRevision: number;
  drafts: SavedChatDraft[];
  draftCount: number;
};

function validDraftMaxTokens(value: unknown): value is number | null {
  return value === null || (typeof value === 'number' && Number.isSafeInteger(value) && value > 0);
}

function generateDraftId(): string {
  if (typeof globalThis.crypto?.randomUUID === 'function') {
    return globalThis.crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof globalThis.crypto?.getRandomValues === 'function') {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < 16; i += 1) bytes[i] = Math.floor(Math.random() * 256);
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export function hasMeaningfulChatDraft(draft: ChatDraft): boolean {
  return (
    draft.prompt.trim().length > 0 ||
    draft.attachments.length > 0 ||
    draft.settings.systemPrompt.trim().length > 0
  );
}

export function canonicalDraftBody(draft: ChatDraft): string {
  const normalized: ChatDraft = {
    ...(draft.keyId ? { keyId: draft.keyId } : {}),
    sessionId: draft.sessionId,
    prompt: draft.prompt,
    models: [...draft.models],
    attachments: draft.attachments.map(file => ({
      name: file.name,
      type: file.type,
      content: file.content,
    })),
    settings: {
      systemPrompt: draft.settings.systemPrompt,
      maxTokens: draft.settings.maxTokens,
      temperature: draft.settings.temperature,
      logPayloads: draft.settings.logPayloads,
    },
  };
  return JSON.stringify(normalized);
}

function parseDraftPayload(raw: unknown): ChatDraft {
  const p = raw as ChatDraft | null;
  if (
    !p ||
    typeof p !== 'object' ||
    (p.keyId != null && typeof p.keyId !== 'string') ||
    typeof p.prompt !== 'string' ||
    (p.sessionId !== null && typeof p.sessionId !== 'string') ||
    !Array.isArray(p.models) ||
    p.models.length > 4 ||
    !p.models.every(m => typeof m === 'string') ||
    !Array.isArray(p.attachments) ||
    p.attachments.length > 4 ||
    !p.attachments.every(
      a =>
        a &&
        typeof a.name === 'string' &&
        ['image', 'text'].includes(a.type) &&
        typeof a.content === 'string',
    ) ||
    !p.settings ||
    typeof p.settings.systemPrompt !== 'string' ||
    !validDraftMaxTokens(p.settings.maxTokens) ||
    !Number.isFinite(p.settings.temperature) ||
    p.settings.temperature < 0 ||
    p.settings.temperature > 2 ||
    typeof p.settings.logPayloads !== 'boolean'
  ) {
    throw new Error('Invalid draft response');
  }
  return {
    ...(p.keyId ? { keyId: p.keyId } : {}),
    sessionId: p.sessionId,
    prompt: p.prompt,
    models: [...p.models],
    attachments: p.attachments.map(a => ({ name: a.name, type: a.type, content: a.content })),
    settings: {
      systemPrompt: p.settings.systemPrompt,
      maxTokens: p.settings.maxTokens,
      temperature: p.settings.temperature,
      logPayloads: p.settings.logPayloads,
    },
  };
}

function parseSavedDraft(raw: unknown): SavedChatDraft {
  const item = raw as Partial<SavedChatDraft> | null;
  if (
    !item ||
    typeof item !== 'object' ||
    typeof item.id !== 'string' ||
    !item.id ||
    !Number.isSafeInteger(item.revision) ||
    (item.revision as number) < 1 ||
    (item.session_id !== null && item.session_id !== undefined && typeof item.session_id !== 'string') ||
    typeof item.updated_at !== 'string'
  ) {
    throw new Error('Invalid draft response');
  }
  const reference = isReadableDraftReference(item.reference) ? item.reference.trim() : undefined;
  return {
    id: item.id,
    ...(reference ? { reference } : {}),
    session_id: item.session_id ?? null,
    payload: parseDraftPayload(item.payload),
    revision: item.revision as number,
    created_at: typeof item.created_at === 'string' ? item.created_at : item.updated_at,
    updated_at: item.updated_at,
    expires_at: typeof item.expires_at === 'string' ? item.expires_at : item.updated_at,
  };
}

function parseDraftListResponse(value: unknown): ChatDraftListSnapshot {
  const data = (value as { data?: { drafts?: unknown[] } })?.data;
  if (!data || !Array.isArray(data.drafts)) {
    throw new Error('Invalid draft response');
  }
  return {
    drafts: data.drafts.map(parseSavedDraft),
  };
}

function parseDraftSaveResponse(value: unknown): { draft: SavedChatDraft; draftCount: number } {
  const data = (value as { data?: { draft?: unknown; draft_count?: unknown } })?.data;
  if (!data) throw new Error('Invalid draft response');
  const draft = parseSavedDraft(data.draft);
  const draftCount =
    typeof data.draft_count === 'number' && Number.isSafeInteger(data.draft_count) && data.draft_count >= 1
      ? data.draft_count
      : 1;
  return { draft, draftCount };
}

function sortDraftsByRecency(items: SavedChatDraft[]): SavedChatDraft[] {
  return [...items].sort((a, b) => {
    const diff = Date.parse(b.updated_at) - Date.parse(a.updated_at);
    if (Number.isFinite(diff) && diff !== 0) return diff;
    return b.id.localeCompare(a.id);
  });
}

function upsertDraft(items: SavedChatDraft[], next: SavedChatDraft): SavedChatDraft[] {
  return sortDraftsByRecency([next, ...items.filter(item => item.id !== next.id)]);
}

const prefetchedDraftLists = new Map<string, Promise<ChatDraftListSnapshot>>();

export function prefetchChatDrafts(
  token: string,
  endpoint: string,
  signal?: AbortSignal,
): Promise<ChatDraftListSnapshot> {
  const key = `${token}:${endpoint}`;
  const req = fetch(endpoint, {
    headers: { authorization: `Bearer ${token}` },
    cache: 'no-store',
    signal,
  }).then(async response => {
    if (!response.ok) throw new Error('Draft read failed');
    const parsed = parseDraftListResponse(await response.json());
    if (token && endpoint && !signal?.aborted) {
      primeQuery(token, endpoint, parsed);
    }
    return parsed;
  });
  prefetchedDraftLists.set(key, req);
  signal?.addEventListener(
    'abort',
    () => {
      if (prefetchedDraftLists.get(key) === req) prefetchedDraftLists.delete(key);
    },
    { once: true },
  );
  return req;
}

export function clearPrefetchedChatDrafts(token: string, endpoint: string) {
  prefetchedDraftLists.delete(`${token}:${endpoint}`);
}

/**
 * BC1 (.138) server-backed distinct unsent composer drafts.
 * - Opening, Use links, hydration, catalog/key defaults, fetching, retrying, loading a draft,
 *   or explicit New NEVER write an empty draft.
 * - Writes attach strictly to genuine user edits (`markEdited()`).
 * - Divergent concurrent tabs automatically fork into distinct server drafts (zero conflict alerts).
 * - Real interruptions stay editable in memory and retry automatically on reconnect without
 *   replaying paid requests or using browser-only storage.
 * - Explicit send clears only the exact consumed `(draftId, revision)`.
 */
export function useChatDraft({
  token,
  endpoint,
  identity,
  enabled,
  value,
  restore,
}: {
  token: string;
  endpoint: string;
  identity: string;
  enabled: boolean;
  value: ChatDraft;
  /** Called after loading drafts (explicit=false) or picking one in the drafts dialog (explicit=true). */
  restore: (
    drafts: SavedChatDraft[],
    options?: { explicit?: boolean },
  ) => { draft: SavedChatDraft; normalizedPayload?: ChatDraft } | null;
}) {
  const current = useRef(value);
  current.current = value;
  const onRestore = useRef(restore);
  onRestore.current = restore;
  const liveIdentity = useRef(identity);
  liveIdentity.current = identity;

  const userEditedRef = useRef(false);
  const confirmedBodyRef = useRef<string | null>(null);
  const activeDraftRef = useRef<{ id: string | null; reference: string | null; revision: number }>({
    id: null,
    reference: null,
    revision: 0,
  });
  const draftsRef = useRef<SavedChatDraft[]>([]);

  const [editEpoch, setEditEpoch] = useState(0);
  const [loadEpoch, setLoadEpoch] = useState(0);
  const [state, setState] = useState<DraftState>({
    ready: false,
    saving: false,
    saved: false,
    offlinePending: false,
    loadFailed: false,
    error: '',
    conflict: false,
    activeDraftId: null,
    activeDraftReference: null,
    activeRevision: 0,
    drafts: [],
    draftCount: 0,
  });

  const control = useRef<{
    flush: () => Promise<boolean>;
    flushNow: (overridePayload: ChatDraft, options?: { keepalive?: boolean }) => Promise<boolean>;
    refreshDrafts: () => Promise<SavedChatDraft[]>;
    selectDraft: (target: SavedChatDraft) => Promise<boolean>;
    discardDraft: (draftId: string) => Promise<boolean>;
    consumeSentDraft: (ticket: ChatDraftTicket) => Promise<boolean>;
    startFreshDraft: () => void;
    markEdited: () => void;
    hasUnsavedChanges: () => boolean;
    captureTicket: () => ChatDraftTicket | null;
    retry: () => void;
  } | null>(null);

  const serialized = canonicalDraftBody(value);

  useEffect(() => {
    if (!enabled) {
      control.current = null;
      userEditedRef.current = false;
      confirmedBodyRef.current = null;
      activeDraftRef.current = { id: null, reference: null, revision: 0 };
      draftsRef.current = [];
      setState({
        ready: false,
        saving: false,
        saved: false,
        offlinePending: false,
        loadFailed: false,
        error: '',
        conflict: false,
        activeDraftId: null,
        activeDraftReference: null,
        activeRevision: 0,
        drafts: [],
        draftCount: 0,
      });
      return;
    }

    const controller = new AbortController();
    let ready = false;
    let activeFlush: Promise<boolean> | null = null;
    let writeEpoch = 0;
    let inFlightPutController: AbortController | null = null;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;
    let retryDelayMs = 2000;

    const valid = () => !controller.signal.aborted && liveIdentity.current === identity;

    const abortInFlightPut = () => {
      writeEpoch += 1;
      if (inFlightPutController) {
        inFlightPutController.abort();
        inFlightPutController = null;
      }
      activeFlush = null;
    };

    const clearRetryTimer = () => {
      if (retryTimer !== null) {
        clearTimeout(retryTimer);
        retryTimer = null;
      }
    };

    const scheduleAutoRetry = () => {
      clearRetryTimer();
      if (!valid()) return;
      const delay = retryDelayMs;
      retryDelayMs = Math.min(retryDelayMs * 2, 15_000);
      retryTimer = setTimeout(() => {
        retryTimer = null;
        if (!valid()) return;
        if (!ready) {
          setLoadEpoch(v => v + 1);
        } else if (userEditedRef.current) {
          void flush();
        }
      }, delay);
    };

    const syncCache = (list: SavedChatDraft[]) => {
      draftsRef.current = list;
      if (token && endpoint) {
        primeQuery(token, endpoint, { drafts: list });
      }
    };

    const refreshDrafts = async (): Promise<SavedChatDraft[]> => {
      if (!valid()) return draftsRef.current;
      try {
        const response = await fetch(endpoint, {
          headers: { authorization: `Bearer ${token}` },
          cache: 'no-store',
          signal: controller.signal,
        });
        if (!response.ok) return draftsRef.current;
        const parsed = parseDraftListResponse(await response.json());
        if (!valid()) return draftsRef.current;
        const sorted = sortDraftsByRecency(parsed.drafts);
        syncCache(sorted);
        setState(prev => ({
          ...prev,
          drafts: sorted,
          draftCount: sorted.length,
        }));
        return sorted;
      } catch {
        return draftsRef.current;
      }
    };

    const flush = (options?: {
      immediatePayload?: ChatDraft;
      keepalive?: boolean;
      supersedeInFlight?: boolean;
    }): Promise<boolean> => {
      if (options?.immediatePayload) {
        current.current = options.immediatePayload;
        userEditedRef.current = true;
      }
      if (!ready || !valid()) return Promise.resolve(false);
      if (!userEditedRef.current) return Promise.resolve(true);
      if (options?.supersedeInFlight) {
        abortInFlightPut();
      } else if (activeFlush) {
        return activeFlush;
      }

      const myEpoch = writeEpoch;
      const runFlush: Promise<boolean> = (async () => {
        while (valid() && myEpoch === writeEpoch) {
          if (!userEditedRef.current) return true;
          const payload = current.current;
          const body = canonicalDraftBody(payload);
          if (confirmedBodyRef.current === body) {
            userEditedRef.current = false;
            clearRetryTimer();
            retryDelayMs = 2000;
            if (valid() && myEpoch === writeEpoch) {
              setState(prev => ({
                ...prev,
                saving: false,
                saved: Boolean(activeDraftRef.current.id),
                offlinePending: false,
                error: '',
                conflict: false,
              }));
            }
            return true;
          }

          if (
            !validDraftMaxTokens(payload.settings.maxTokens) ||
            !Number.isFinite(payload.settings.temperature) ||
            payload.settings.temperature < 0 ||
            payload.settings.temperature > 2
          ) {
            return false;
          }

          // Never create an empty draft on the server. If the user manually erased
          // all content of an already-saved draft, delete that exact draft revision.
          if (!hasMeaningfulChatDraft(payload)) {
            const existingId = activeDraftRef.current.id;
            const existingRev = activeDraftRef.current.revision;
            if (!existingId || existingRev <= 0) {
              userEditedRef.current = false;
              confirmedBodyRef.current = null;
              clearRetryTimer();
              if (valid()) {
                setState(prev => ({
                  ...prev,
                  saving: false,
                  saved: false,
                  offlinePending: false,
                  error: '',
                  conflict: false,
                }));
              }
              return true;
            }
            setState(prev => ({ ...prev, saving: true, error: '' }));
            try {
              const delResp = await fetch(
                `${endpoint}/${encodeURIComponent(existingId)}?expected_revision=${existingRev}`,
                {
                  method: 'DELETE',
                  cache: 'no-store',
                  signal: controller.signal,
                  headers: { authorization: `Bearer ${token}` },
                },
              );
              if (!valid()) return false;
              if (!delResp.ok && delResp.status !== 409) {
                throw new Error('Draft clear failed');
              }
              const nextList = draftsRef.current.filter(d => d.id !== existingId);
              syncCache(nextList);
              activeDraftRef.current = { id: null, reference: null, revision: 0 };
              confirmedBodyRef.current = null;
              userEditedRef.current = false;
              clearRetryTimer();
              retryDelayMs = 2000;
              setState(prev => ({
                ...prev,
                saving: false,
                saved: false,
                offlinePending: false,
                error: '',
                conflict: false,
                activeDraftId: null,
                activeDraftReference: null,
                activeRevision: 0,
                drafts: nextList,
                draftCount: nextList.length,
              }));
              return true;
            } catch {
              if (!valid()) return false;
              setState(prev => ({
                ...prev,
                saving: false,
                saved: false,
                offlinePending: true,
                error: '',
                conflict: false,
              }));
              scheduleAutoRetry();
              return false;
            }
          }

          let draftId = activeDraftRef.current.id;
          let expectedRevision = activeDraftRef.current.revision;
          if (!draftId) {
            draftId = generateDraftId();
            expectedRevision = 0;
            activeDraftRef.current = { id: draftId, reference: null, revision: 0 };
          }

          setState(prev => ({
            ...prev,
            ready: true,
            saving: true,
            saved: false,
            error: '',
            conflict: false,
          }));

          const putController = new AbortController();
          inFlightPutController = putController;
          const forwardAbort = () => putController.abort();
          controller.signal.addEventListener('abort', forwardAbort, { once: true });
          const requestBody = JSON.stringify({ expected_revision: expectedRevision, payload });
          const useKeepalive = Boolean(options?.keepalive && requestBody.length < 60_000);

          try {
            const response = await fetch(`${endpoint}/${encodeURIComponent(draftId)}`, {
              method: 'PUT',
              cache: 'no-store',
              signal: putController.signal,
              ...(useKeepalive ? { keepalive: true } : {}),
              headers: {
                authorization: `Bearer ${token}`,
                'content-type': 'application/json',
              },
              body: requestBody,
            });
            controller.signal.removeEventListener('abort', forwardAbort);
            if (inFlightPutController === putController) {
              inFlightPutController = null;
            }
            if (!valid() || myEpoch !== writeEpoch) return false;

            // BC1 376–378: If another tab modified this exact draft ID concurrently (409),
            // automatically fork into a brand-new distinct draft ID so BOTH drafts survive
            // without conflict alerts, reload prompts, or lost edits!
            if (response.status === 409) {
              activeDraftRef.current = { id: generateDraftId(), reference: null, revision: 0 };
              continue;
            }
            if (!response.ok) {
              throw new Error(`HTTP ${response.status}`);
            }

            const { draft: savedDraft, draftCount } = parseDraftSaveResponse(await response.json());
            if (!valid() || myEpoch !== writeEpoch) return false;
            if (
              savedDraft.id !== draftId ||
              savedDraft.revision !== expectedRevision + 1 ||
              canonicalDraftBody(savedDraft.payload) !== body
            ) {
              throw new Error('Unconfirmed draft');
            }

            activeDraftRef.current = {
              id: savedDraft.id,
              reference: savedDraft.reference ?? null,
              revision: savedDraft.revision,
            };
            confirmedBodyRef.current = body;
            const updatedList = upsertDraft(draftsRef.current, savedDraft);
            syncCache(updatedList);
            clearRetryTimer();
            retryDelayMs = 2000;

            const latestBody = canonicalDraftBody(current.current);
            const stillHasNewerLocalEdit = latestBody !== body;
            userEditedRef.current = stillHasNewerLocalEdit;

            setState(prev => ({
              ...prev,
              ready: true,
              saving: stillHasNewerLocalEdit,
              saved: !stillHasNewerLocalEdit,
              offlinePending: false,
              loadFailed: false,
              error: '',
              conflict: false,
              activeDraftId: savedDraft.id,
              activeDraftReference: savedDraft.reference ?? null,
              activeRevision: savedDraft.revision,
              drafts: updatedList,
              draftCount: Math.max(draftCount, updatedList.length),
            }));

            if (!stillHasNewerLocalEdit) {
              if (draftCount > updatedList.length) {
                void refreshDrafts();
              }
              return true;
            }
          } catch {
            controller.signal.removeEventListener('abort', forwardAbort);
            if (inFlightPutController === putController) {
              inFlightPutController = null;
            }
            if (!valid() || myEpoch !== writeEpoch || putController.signal.aborted) return false;
            // BC1 379: Keep text editable in memory, announce saving pending, auto-retry on reconnect.
            setState(prev => ({
              ...prev,
              ready: true,
              saving: false,
              saved: false,
              offlinePending: true,
              error: '',
              conflict: false,
            }));
            scheduleAutoRetry();
            return false;
          }
        }
        return false;
      })().finally(() => {
        if (activeFlush === runFlush) {
          activeFlush = null;
        }
      });

      activeFlush = runFlush;
      return runFlush;
    };

    const flushNow = (
      overridePayload: ChatDraft,
      options?: { keepalive?: boolean },
    ): Promise<boolean> =>
      flush({
        immediatePayload: overridePayload,
        keepalive: options?.keepalive ?? true,
        supersedeInFlight: true,
      });

    const consumeSentDraft = async (ticket: ChatDraftTicket): Promise<boolean> => {
      if (!valid()) return false;
      const isCurrentActive = activeDraftRef.current.id === ticket.id;
      if (isCurrentActive) {
        abortInFlightPut();
        activeDraftRef.current = { id: null, reference: null, revision: 0 };
        confirmedBodyRef.current = null;
        userEditedRef.current = false;
        clearRetryTimer();
      }
      try {
        const response = await fetch(
          `${endpoint}/${encodeURIComponent(ticket.id)}?expected_revision=${ticket.revision}`,
          {
            method: 'DELETE',
            cache: 'no-store',
            signal: controller.signal,
            headers: { authorization: `Bearer ${token}` },
          },
        );
        if (!valid()) return false;
        if (response.status === 409) {
          // A newer revision exists on the server; preserve it and refresh the list.
          void refreshDrafts();
          setState(prev => ({
            ...prev,
            saving: false,
            saved: false,
            offlinePending: false,
            error: '',
            conflict: false,
            ...(isCurrentActive ? { activeDraftId: null, activeDraftReference: null, activeRevision: 0 } : {}),
          }));
          return false;
        }
        if (!response.ok) return false;
        const body = (await response.json().catch(() => null)) as {
          data?: { draft_count?: number };
        } | null;
        const nextList = draftsRef.current.filter(item => item.id !== ticket.id);
        syncCache(nextList);
        const serverCount =
          typeof body?.data?.draft_count === 'number' ? body.data.draft_count : nextList.length;
        setState(prev => ({
          ...prev,
          saving: false,
          saved: false,
          offlinePending: false,
          error: '',
          conflict: false,
          ...(isCurrentActive ? { activeDraftId: null, activeDraftReference: null, activeRevision: 0 } : {}),
          drafts: nextList,
          draftCount: Math.max(serverCount, nextList.length),
        }));
        return true;
      } catch {
        if (valid() && isCurrentActive) {
          setState(prev => ({
            ...prev,
            saving: false,
            saved: false,
            offlinePending: false,
            error: '',
            conflict: false,
            activeDraftId: null,
            activeDraftReference: null,
            activeRevision: 0,
          }));
        }
        return false;
      }
    };

    const selectDraft = async (target: SavedChatDraft): Promise<boolean> => {
      if (!valid()) return false;
      // Preserve any unsaved work currently in this tab BEFORE switching to another draft!
      if (userEditedRef.current && hasMeaningfulChatDraft(current.current)) {
        const savedCurrent = await flush();
        if (!savedCurrent || !valid()) return false;
      }
      const latest = draftsRef.current.find(d => d.id === target.id) ?? target;
      const result = onRestore.current([latest], { explicit: true });
      const bound = result?.draft ?? latest;
      const normalized = result?.normalizedPayload ?? bound.payload;
      activeDraftRef.current = {
        id: bound.id,
        reference: bound.reference ?? null,
        revision: bound.revision,
      };
      confirmedBodyRef.current = canonicalDraftBody(normalized);
      userEditedRef.current = false;
      clearRetryTimer();
      setState(prev => ({
        ...prev,
        ready: true,
        saving: false,
        saved: true,
        offlinePending: false,
        error: '',
        conflict: false,
        activeDraftId: bound.id,
        activeDraftReference: bound.reference ?? null,
        activeRevision: bound.revision,
      }));
      return true;
    };

    const discardDraft = async (draftId: string): Promise<boolean> => {
      if (!valid()) return false;
      try {
        const response = await fetch(`${endpoint}/${encodeURIComponent(draftId)}`, {
          method: 'DELETE',
          cache: 'no-store',
          signal: controller.signal,
          headers: { authorization: `Bearer ${token}` },
        });
        if (!valid() || !response.ok) return false;
        const body = (await response.json().catch(() => null)) as {
          data?: { draft_count?: number };
        } | null;
        const nextList = draftsRef.current.filter(item => item.id !== draftId);
        syncCache(nextList);
        const wasActive = activeDraftRef.current.id === draftId;
        if (wasActive) {
          activeDraftRef.current = { id: null, reference: null, revision: 0 };
          confirmedBodyRef.current = null;
          userEditedRef.current = false;
        }
        const serverCount =
          typeof body?.data?.draft_count === 'number' ? body.data.draft_count : nextList.length;
        setState(prev => ({
          ...prev,
          ...(wasActive
            ? {
                activeDraftId: null,
                activeDraftReference: null,
                activeRevision: 0,
                saved: false,
                offlinePending: false,
                error: '',
              }
            : {}),
          drafts: nextList,
          draftCount: Math.max(serverCount, nextList.length),
        }));
        return true;
      } catch {
        return false;
      }
    };

    const startFreshDraft = () => {
      abortInFlightPut();
      activeDraftRef.current = { id: null, reference: null, revision: 0 };
      confirmedBodyRef.current = null;
      userEditedRef.current = false;
      clearRetryTimer();
      setState(prev => ({
        ...prev,
        saving: false,
        saved: false,
        offlinePending: false,
        error: '',
        conflict: false,
        activeDraftId: null,
        activeDraftReference: null,
        activeRevision: 0,
      }));
    };

    const markEdited = () => {
      userEditedRef.current = true;
      setEditEpoch(v => v + 1);
      setState(prev => (prev.saved ? { ...prev, saved: false } : prev));
    };

    const hasUnsavedChanges = () => {
      if (!userEditedRef.current) return false;
      if (!hasMeaningfulChatDraft(current.current)) return false;
      return canonicalDraftBody(current.current) !== confirmedBodyRef.current;
    };

    const captureTicket = (): ChatDraftTicket | null => {
      const { id, revision } = activeDraftRef.current;
      return id && revision > 0 ? { id, revision } : null;
    };

    const retry = () => {
      clearRetryTimer();
      retryDelayMs = 2000;
      if (!ready) {
        setLoadEpoch(v => v + 1);
      } else {
        void flush();
      }
    };

    control.current = {
      flush,
      flushNow,
      refreshDrafts,
      selectDraft,
      discardDraft,
      consumeSentDraft,
      startFreshDraft,
      markEdited,
      hasUnsavedChanges,
      captureTicket,
      retry,
    };

    const handleOnline = () => {
      if (!valid()) return;
      retryDelayMs = 2000;
      clearRetryTimer();
      if (!ready) {
        setLoadEpoch(v => v + 1);
      } else if (userEditedRef.current) {
        void flush();
      }
    };
    window.addEventListener('online', handleOnline);

    setState(prev => ({
      ...prev,
      ready: false,
      saving: false,
      loadFailed: false,
      error: '',
      conflict: false,
    }));

    const prefetchKey = `${token}:${endpoint}`;
    const prefetched = prefetchedDraftLists.get(prefetchKey);
    if (prefetched) prefetchedDraftLists.delete(prefetchKey);
    const readList =
      prefetched ??
      fetch(endpoint, {
        headers: { authorization: `Bearer ${token}` },
        cache: 'no-store',
        signal: controller.signal,
      }).then(async response => {
        if (!response.ok) throw new Error('Draft read failed');
        return parseDraftListResponse(await response.json());
      });

    void readList
      .then(listSnapshot => {
        if (!valid()) return;
        const sorted = sortDraftsByRecency(listSnapshot.drafts);
        syncCache(sorted);

        // Only restore automatically when the user hasn't already started typing locally.
        if (!userEditedRef.current) {
          const restored = onRestore.current(sorted, { explicit: false });
          if (restored) {
            activeDraftRef.current = {
              id: restored.draft.id,
              reference: restored.draft.reference ?? null,
              revision: restored.draft.revision,
            };
            confirmedBodyRef.current = canonicalDraftBody(
              restored.normalizedPayload ?? restored.draft.payload,
            );
            userEditedRef.current = false;
            ready = true;
            setState({
              ready: true,
              saving: false,
              saved: true,
              offlinePending: false,
              loadFailed: false,
              error: '',
              conflict: false,
              activeDraftId: restored.draft.id,
              activeDraftReference: restored.draft.reference ?? null,
              activeRevision: restored.draft.revision,
              drafts: sorted,
              draftCount: sorted.length,
            });
            return;
          }
          activeDraftRef.current = { id: null, reference: null, revision: 0 };
          confirmedBodyRef.current = null;
        }

        ready = true;
        setState({
          ready: true,
          saving: false,
          saved: false,
          offlinePending: false,
          loadFailed: false,
          error: '',
          conflict: false,
          activeDraftId: activeDraftRef.current.id,
          activeDraftReference: activeDraftRef.current.reference,
          activeRevision: activeDraftRef.current.revision,
          drafts: sorted,
          draftCount: sorted.length,
        });
      })
      .catch(() => {
        if (!valid()) return;
        setState(prev => ({
          ...prev,
          ready: false,
          saving: false,
          loadFailed: true,
          error: 'Could not load your saved draft.',
          conflict: false,
        }));
        scheduleAutoRetry();
      });

    return () => {
      window.removeEventListener('online', handleOnline);
      clearRetryTimer();
      controller.abort();
      control.current = null;
    };
  }, [token, endpoint, identity, enabled, loadEpoch]);

  // Debounced autosave triggers STRICTLY on genuine user edits (`editEpoch` + `userEditedRef`).
  // Hydration, catalog defaults, key defaults, fetching, or restoring NEVER trigger PUT!
  useEffect(() => {
    if (!state.ready || !userEditedRef.current) return;
    if (confirmedBodyRef.current === serialized) return;
    const timer = setTimeout(() => void control.current?.flush(), 500);
    return () => clearTimeout(timer);
  }, [serialized, editEpoch, state.ready]);

  return {
    ...state,
    markEdited: () => control.current?.markEdited(),
    hasUnsavedChanges: () => control.current?.hasUnsavedChanges() ?? false,
    flush: () => control.current?.flush() ?? Promise.resolve(false),
    flushNow: (overridePayload: ChatDraft, options?: { keepalive?: boolean }) =>
      control.current?.flushNow(overridePayload, options) ?? Promise.resolve(false),
    refreshDrafts: () => control.current?.refreshDrafts() ?? Promise.resolve([]),
    selectDraft: (target: SavedChatDraft) => control.current?.selectDraft(target) ?? Promise.resolve(false),
    discardDraft: (draftId: string) => control.current?.discardDraft(draftId) ?? Promise.resolve(false),
    consumeSentDraft: (ticket: ChatDraftTicket) =>
      control.current?.consumeSentDraft(ticket) ?? Promise.resolve(false),
    startFreshDraft: () => control.current?.startFreshDraft(),
    captureTicket: () => control.current?.captureTicket() ?? null,
    retry: () => control.current?.retry(),
  };
}

export function peekCachedDraftList(
  token: string | null | undefined,
  endpoint: string,
): ChatDraftListSnapshot | undefined {
  return token ? peekQuery<ChatDraftListSnapshot>(token, endpoint) : undefined;
}
