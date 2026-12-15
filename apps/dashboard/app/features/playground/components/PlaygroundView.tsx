import { applyFocusReturnOnClose, scheduleSafeFocusReturn } from '@/lib/focus-return';
import { promptCategories, promptExamples } from '../starter-prompts';
import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { Empty, EmptyHeader, EmptyDescription, EmptyMedia, EmptyTitle, EmptyContent } from '@/components/ui/empty';
import { cachedKeyGet } from '@/features/keys/api';
import { peekQuery, primeQuery, invalidateForMutation } from '@/lib/query-cache';
import { formatLocalizedMessage, translateUI, readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import { Alert, AlertDescription } from '@/components/ui/alert';
import { ListRowsSkeleton, TableSkeleton } from '@/components/PageSkeletons';
import { generationOutcome } from '../generation-outcome';
import { useGenerationKeys } from '@/features/generations/useGenerationKeys';
import { GenerationSessionBindings } from '@/features/generations/GenerationsLayout';
import GenerationComposer, { GenerationComposerCover } from '@/features/generations/GenerationComposer';
import { buildChatContextPanelData, openGenerationsContextRun } from '@/features/generations/GenerationsContextPanel';
import VideoArchivedSessions from '@/features/generations/VideoArchivedSessions';
import { Popover, PopoverAnchor, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { Checkbox } from '@/components/ui/checkbox';
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible';
import { SidebarMenuAction, useSidebar } from '@/components/ui/sidebar';
import { Textarea } from '@/components/ui/textarea';
import { Table as ShadcnTable, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { useNewChatAction } from '../useNewChatAction';
import { useDraftNavigation } from '../useDraftNavigation';
import {
  useChatDraft,
  prefetchChatDrafts,
  clearPrefetchedChatDrafts,
  peekCachedDraftList,
  hasMeaningfulChatDraft,
  isReadableDraftReference,
  type ChatDraft,
  type SavedChatDraft,
  type ChatDraftListSnapshot,
} from '../useChatDraft';
import { IconX as X, IconDots as MoreHorizontal, IconPencil as Pencil, IconTrash as Trash, IconArchive as Archive, IconDownload as Download, IconPaperclip as Paperclip, IconFlask as FlaskConical, IconArrowRight as ArrowRight, IconArrowUp as ArrowUp, IconBrain as Brain, IconChevronDown as ChevronDown, IconCopy as ClipboardCopy, IconKey as KeyRound, IconAdjustmentsHorizontal as Settings2, IconSquare as Square, IconStopwatch as Timer, IconMessageChatbot, IconVideo as Video } from "@tabler/icons-react";
import PlaygroundModelPickerDialog, { type ModelRateDetails } from './PlaygroundModelPickerDialog';
import PlaygroundArtifactResponse from './WebArtifactPreview';
import { extractPreviewableWebArtifact } from '../web-preview';
import GenerationKeyPicker from '@/features/generations/GenerationKeyPicker';
import { QuickKeyDialog, useQuickKeyProvisioner } from '@/features/generations/QuickKeyDialog';
import ChatTurnAttachments, { type ChatAttachment } from './ChatTurnAttachments';
import { Link, useLocation, useNavigate, useParams } from 'react-router';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger, DropdownMenuItem } from '@/components/ui/dropdown-menu';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { requestCharges } from '@/lib/customer-tariff';
import { formatExactUnitAtoms, money } from '@/lib/money';
import { usePlatformCurrency } from '@/shell/platform-currency';
import { useWorkspaceVideo } from '@/features/provider-modules/useWorkspaceVideo';
import { useDashboardContext } from '@/shell/dashboard-context';
import { workspacePathSegment } from '@/shell/workspace-route';
import ProviderLogo from '@/components/ProviderLogo';
import { modelIdentity, disambiguatedCatalogTitle } from '@/lib/providers';
import ReactMarkdown from 'react-markdown';
import remarkMath from 'remark-math';
import remarkGfm from 'remark-gfm';
import rehypeKatex from 'rehype-katex';
import 'katex/dist/katex.min.css';
import { mathDelimiters } from '../math-delimiters';
import { branchMessages, userMessage, type ConversationMessage } from '../conversation';

type Scope = { organizationId: string; workspaceId: string; workspaceName?: string };
type Usage = { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number };
type ChatPart = { content?: unknown; reasoning?: unknown; reasoning_content?: unknown };
type ChatResponse = { choices?: Array<{ message?: ChatPart; delta?: ChatPart; finish_reason?: unknown }>; usage?: Usage };
type CustomerChargeLine = {
  kind:
    | 'input'
    | 'cached_input'
    | 'cache_write_input'
    | 'output'
    | 'reasoning_output'
    | 'request_fee'
    | 'minimum_adjustment'
    | 'adjustment';
  tokens?: string;
  rate_per_million_nanos?: string;
  amount_nanos: string;
  cached_tokens_included_at_same_rate?: string;
};
type CustomerChargeBreakdown = {
  currency: string;
  total_nanos: string;
  lines: CustomerChargeLine[];
  cached_prompt_tokens_included_in_input?: string;
  cached_prompt_rate_separate: boolean;
  context_tier_minimum_input_tokens?: string;
  request_fee_nanos?: string;
  minimum_charge_nanos?: string;
};
type RequestLedgerEntry = {
  attempt_id: string;
  reference?: string;
  prompt_tokens?: string | null;
  completion_tokens?: string | null;
  cached_input_tokens?: string | null;
  customer_charge_nanos: string | null;
  customer_charge_status: string;
  customer_charge_currency: string | null;
  customer_charge_breakdown?: CustomerChargeBreakdown | null;
};
type ComparisonResult = {
  httpStatus?: number;
  model: string;
  content: string;
  reasoning?: string;
  elapsedMs: number;
  promptTokens: number | null;
  completionTokens: number | null;
  totalTokens: number | null;
  attemptId: string | null;
  attemptReference?: string;
  error: string | null;
  finishReason?: string | null;
  phase: 'connecting' | 'streaming' | 'complete' | 'failed' | 'cancelled';
  customerChargeNanos: string | null;
  customerChargeStatus: string;
  customerChargeCurrency: string | null;
  customerChargeBreakdown?: CustomerChargeBreakdown | null;
};
type SavedTurn = { prompt: string; results: ComparisonResult[]; attachments?: ChatAttachment[] };
type SavedComparison = SavedTurn & { title?: string; id: string; reference?: string; createdAt: number; turns?: SavedTurn[]; settings?: { systemPrompt: string; maxTokens?: number | null; temperature: number; logPayloads?: boolean } };
type ComparisonMetric = 'requests' | 'elapsed' | 'prompt' | 'completion' | 'total' | 'cash';
const maxComparisonModels = 4;
const minComparisonModels = 1;

const comparisonMetrics: Array<{ key: ComparisonMetric; label: string }> = [
  { key: 'requests', label: 'Client attempts' },
  { key: 'elapsed', label: 'Client round-trip' },
  { key: 'prompt', label: 'Prompt tokens' },
  { key: 'completion', label: 'Output tokens' },
  { key: 'total', label: 'Total tokens' },
  { key: 'cash', label: 'Customer charge' },
];

function isReadableChatReference(value: string | null | undefined): value is string {
  return typeof value === 'string' && /^chat-[1-9][0-9]{0,18}$/.test(value);
}

function singleFollowUpModels(results: ComparisonResult[], usableModels: string[]): string[] {
  const models = results.map(result => result.model).filter(Boolean);
  if (models.length === 0) return [];
  if (usableModels.length > 0) {
    const firstUsable = models.find(model => usableModels.includes(model));
    if (firstUsable) return [firstUsable];
  }
  return [models[0]];
}

function hasPositiveSettledCharge(result: ComparisonResult): boolean {
  if (result.customerChargeStatus !== 'charged' || result.customerChargeNanos == null) return false;
  try {
    return BigInt(result.customerChargeNanos) > 0n;
  } catch {
    return false;
  }
}

function mergeAuthoritativeCharge(
  prev: ComparisonResult,
  entry: RequestLedgerEntry | undefined,
): ComparisonResult {
  if (!entry) {
    if (hasPositiveSettledCharge(prev)) return prev;
    if (prev.phase === 'complete' && prev.attemptId && prev.customerChargeStatus === 'unknown') {
      return { ...prev, customerChargeStatus: 'pending' };
    }
    return prev;
  }
  // BI1 (409–410): A positive settled charge must never regress to zero or unknown on navigation/refresh.
  if (hasPositiveSettledCharge(prev)) {
    const entryChargedPositive =
      entry.customer_charge_status === 'charged' &&
      entry.customer_charge_nanos != null &&
      (() => {
        try {
          return BigInt(entry.customer_charge_nanos) > 0n;
        } catch {
          return false;
        }
      })();
    if (!entryChargedPositive) {
      return {
        ...prev,
        attemptReference: entry.reference ?? prev.attemptReference,
        customerChargeBreakdown: entry.customer_charge_breakdown ?? prev.customerChargeBreakdown ?? null,
      };
    }
  }
  return {
    ...prev,
    attemptReference: entry.reference ?? prev.attemptReference,
    customerChargeNanos:
      entry.customer_charge_status === 'charged' ? entry.customer_charge_nanos : null,
    customerChargeStatus: entry.customer_charge_status ?? prev.customerChargeStatus,
    customerChargeCurrency: entry.customer_charge_currency ?? prev.customerChargeCurrency,
    customerChargeBreakdown: entry.customer_charge_breakdown ?? prev.customerChargeBreakdown ?? null,
  };
}

function isPendingCharge(result: ComparisonResult): boolean {
  return (
    result.customerChargeStatus === 'pending' ||
    (result.phase === 'complete' && Boolean(result.attemptId) && result.customerChargeStatus === 'unknown')
  );
}

function customerCharge(result: ComparisonResult) {
  if (result.customerChargeStatus === 'charged' && result.customerChargeNanos != null && result.customerChargeCurrency) return money(result.customerChargeNanos, result.customerChargeCurrency);
  switch (result.customerChargeStatus) {
    case 'owner_funded': return translateUI('No Niu charge');
    case 'pending': return translateUI('Checking charge…');
    case 'unpriced': return translateUI('No rate');
    case 'not_charged': return translateUI('Not charged');
    default: return result.phase === 'complete' && result.attemptId ? translateUI('Checking charge…') : translateUI('Unknown');
  }
}

function metricValue(result: ComparisonResult, metric: ComparisonMetric) {
  if (metric === 'requests') return '1';
  if (metric === 'elapsed') return formatLocalizedMessage('{0} ms{1}', [result.elapsedMs.toLocaleString(readUILocale()), result.phase === 'failed' ? ' · '+translateUI('Failed') : result.phase === 'cancelled' ? ' · '+translateUI('Cancelled') : result.phase === 'streaming' || result.phase === 'connecting' ? ' · '+translateUI('Running') : ''], readUILocale());
  if (metric === 'prompt') return result.promptTokens == null ? translateUI('Unknown') : result.promptTokens.toLocaleString(readUILocale());
  if (metric === 'completion') return result.completionTokens == null ? translateUI('Unknown') : result.completionTokens.toLocaleString(readUILocale());
  if (metric === 'total') return result.totalTokens == null ? translateUI('Unknown') : result.totalTokens.toLocaleString(readUILocale());
  return customerCharge(result);
}

function numericDelta(baseline: number, candidate: number, unit: 'ms' | 'tokens') {
  if (baseline === candidate) return translateUI('Same');
  const sign = candidate < baseline ? '−' : '+';
  return `${sign}${Math.abs(candidate - baseline).toLocaleString(readUILocale())} ${unit}`;
}

function metricDifference(baseline: ComparisonResult, candidate: ComparisonResult, metric: ComparisonMetric) {
  if (metric === 'requests') return translateUI('Same');
  if (baseline.phase !== 'complete' || candidate.phase !== 'complete' || baseline.finishReason !== 'stop' || candidate.finishReason !== 'stop') return translateUI('Not comparable');
  if (metric === 'elapsed') return numericDelta(baseline.elapsedMs, candidate.elapsedMs, 'ms');
  if (metric === 'prompt' || metric === 'completion' || metric === 'total') {
    const baselineValue = metric === 'prompt' ? baseline.promptTokens : metric === 'completion' ? baseline.completionTokens : baseline.totalTokens;
    const candidateValue = metric === 'prompt' ? candidate.promptTokens : metric === 'completion' ? candidate.completionTokens : candidate.totalTokens;
    return baselineValue === null || candidateValue === null ? translateUI('Unknown') : numericDelta(baselineValue, candidateValue, 'tokens');
  }

  const baselineValue = baseline.customerChargeNanos;
  const candidateValue = candidate.customerChargeNanos;
  if (baseline.customerChargeStatus !== 'charged' || candidate.customerChargeStatus !== 'charged' || baselineValue == null || candidateValue == null || !baseline.customerChargeCurrency || !candidate.customerChargeCurrency) return translateUI('Unknown');
  if (baseline.customerChargeCurrency !== candidate.customerChargeCurrency) return translateUI('Different currencies');
  const baselineAmount = BigInt(baselineValue);
  const candidateAmount = BigInt(candidateValue);
  if (baselineAmount === candidateAmount) return translateUI('Same');
  const sign = candidateAmount < baselineAmount ? '−' : '+';
  const difference = candidateAmount < baselineAmount ? baselineAmount - candidateAmount : candidateAmount - baselineAmount;
  return `${sign}${money(difference.toString(), baseline.customerChargeCurrency)}`;
}

function errorMessage(payload: unknown, fallback: string) {
  if (payload && typeof payload === 'object' && 'error' in payload) {
    const error = (payload as { error?: { message?: unknown } }).error;
    if (typeof error?.message === 'string' && error.message.trim()) return error.message;
  }
  return fallback;
}

async function responseData<T>(response: Response): Promise<T> {
  const payload = await response.json().catch(() => null) as { data?: T } | null;
  if (!response.ok) throw new Error(errorMessage(payload, formatLocalizedMessage('Request failed ({0}).', [response.status], readUILocale())));
  return (payload && 'data' in payload ? payload.data : payload) as T;
}

const defaultTemperature = 0.7;

function validMaxTokens(value: number | null): boolean {
  return value === null || (Number.isSafeInteger(value) && value > 0);
}

function ReasoningPanel({ reasoning, thinking }: { reasoning: string; thinking: boolean }) {
  const { t: uiT } = useUILocale();
  const [manualOpen, setManualOpen] = useState<boolean | null>(null);
  const open = manualOpen ?? thinking;
  return (
    <Collapsible open={open} onOpenChange={setManualOpen} className="playground-reasoning">
      <CollapsibleTrigger asChild>
        <Button type="button" variant="ghost" size="sm" className="playground-reasoning-trigger">
          <Brain size={14} aria-hidden="true" />
          <span>{thinking ? uiT('Thinking…', '思考中…') : uiT('Thinking', '思考过程')}</span>
          <ChevronDown size={14} className={open ? 'rotate-180 transition-transform' : 'transition-transform'} aria-hidden="true" />
        </Button>
      </CollapsibleTrigger>
      <CollapsibleContent className="playground-reasoning-content">
        <div className="playground-reasoning-body">{reasoning}</div>
      </CollapsibleContent>
    </Collapsible>
  );
}

function responseText(value: unknown) {
  if (typeof value === 'string') return value;
  if (Array.isArray(value)) {
    return value.map(part => part && typeof part === 'object' && 'text' in part && typeof part.text === 'string' ? part.text : '').filter(Boolean).join('\n');
  }
  return value == null ? '' : JSON.stringify(value, null, 2);
}

function reasoningText(source?: ChatPart | null) {
  if (!source) return '';
  const raw = source.reasoning_content ?? source.reasoning;
  if (raw == null) return '';
  return responseText(raw);
}

function tokenCount(value: unknown) {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

/** Resolves when the submission is stopped; keeps startup waits interruptible. */
function abortSignalPromise(signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve();
  return new Promise(resolve => signal.addEventListener('abort', () => resolve(), { once: true }));
}

async function runModel(
  model: string,
  apiKey: string,
  messages: ConversationMessage[],
  maxTokens: number | null,
  temperature: number | undefined,
  signal: AbortSignal,
  onUpdate: (result: ComparisonResult) => void,
  endpoint = '/v1/chat/completions',
  logPayloads = true,
  keyId?: string,
  workspaceId?: string,
): Promise<ComparisonResult> {
  const startedAt = performance.now();
  let attemptId: string | null = null;
  let content = '';
  let reasoning = '';
  let finishReason: string | null = null;
  let promptTokens: number | null = null;
  let completionTokens: number | null = null;
  let totalTokens: number | null = null;
  const result = (phase: ComparisonResult['phase'], error: string | null = null): ComparisonResult => ({
    model,
    content,
    ...(reasoning ? { reasoning } : {}),
    elapsedMs: Math.round(performance.now() - startedAt),
    promptTokens,
    completionTokens,
    totalTokens,
    attemptId,
    error,
    phase,
    finishReason,
    customerChargeNanos: null,
    customerChargeStatus: 'unknown',
    customerChargeCurrency: null,
  });

  function applyUsage(usage: Usage | undefined) {
    promptTokens = tokenCount(usage?.prompt_tokens) ?? promptTokens;
    completionTokens = tokenCount(usage?.completion_tokens) ?? completionTokens;
    totalTokens = tokenCount(usage?.total_tokens) ?? (promptTokens !== null && completionTokens !== null ? promptTokens + completionTokens : totalTokens);
  }

  try {
    const requestBody: Record<string, unknown> = {
      model,
      messages,
      stream: true,
      stream_options: { include_usage: true },
    };
    if (maxTokens !== null) {
      requestBody.max_completion_tokens = maxTokens;
    }
    if (temperature !== undefined) {
      requestBody.temperature = temperature;
    }
    const response = await fetch(endpoint, {
      method: 'POST',
      headers: {
        authorization: `Bearer ${apiKey}`,
        'content-type': 'application/json',
        accept: 'text/event-stream',
        'x-niu-log-payloads': String(logPayloads),
        ...(keyId ? { 'x-niu-key-id': keyId } : workspaceId ? { 'x-niu-workspace-id': workspaceId } : {}),
      },
      body: JSON.stringify(requestBody),
      signal,
    });
    attemptId = response.headers.get('x-niu-attempt-id');
    if (response.status === 401 && (keyId || workspaceId)) {
      const session = await fetch('/api/v1/session', { headers: { authorization: `Bearer ${apiKey}` }, signal });
      if (session.status === 401) {
        sessionStorage.setItem('niu.login-return', location.pathname + location.search);
        window.location.assign(`${import.meta.env.BASE_URL}login`);
        throw new Error('Your session expired. Redirecting to sign in…');
      }
    }
    if (!response.ok) {
      const payload = await response.json().catch(() => null);
      const failed = result('failed', errorMessage(payload, formatLocalizedMessage('Request failed ({0}).', [response.status], readUILocale())));
      failed.httpStatus = response.status;
      onUpdate(failed);
      return failed;
    }
    const contentType = response.headers.get('content-type') ?? '';
    if (!contentType.includes('text/event-stream')) {
      const payload = await response.json().catch(() => null) as ChatResponse | null;
      if (payload && typeof payload === 'object' && 'error' in payload) {
        throw new Error(errorMessage(payload, 'Niu reported an error during generation.'));
      }
      const message = Array.isArray(payload?.choices) ? payload.choices[0]?.message : null;
      if (!message || typeof message !== 'object') {
        throw new Error('Niu returned an invalid chat response. Inspect the request before trying again.');
      }
      finishReason = typeof payload?.choices?.[0]?.finish_reason === 'string' ? payload.choices[0].finish_reason.slice(0,128) : null;
      reasoning = reasoningText(message);
      content = responseText(message.content);
      applyUsage(payload?.usage);
      const complete = result('complete');
      onUpdate(complete);
      return complete;
    }
    if (!response.body) throw new Error('Niu returned an empty streaming response.');

    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let buffered = '';
    let completed = false;
    let terminalReceived = false;
    const consumeEvent = (event: string) => {
      const data = event.split(/\r?\n/).filter(line => line.startsWith('data:')).map(line => line.slice(5).trimStart()).join('\n').trim();
      if (!data) return;
      if (data === '[DONE]') {terminalReceived = true;return;}
      const errorEvent = event.split(/\r?\n/).some(line => /^event:\s*error\s*$/.test(line));
      let payload: ChatResponse;
      try { payload = JSON.parse(data) as ChatResponse; }
      catch { throw new Error('Niu returned malformed streaming data.'); }
      if (!payload || typeof payload !== 'object' || Array.isArray(payload) || (payload.choices !== undefined && !Array.isArray(payload.choices))) {
        throw new Error('Niu returned invalid streaming data. Inspect the request before trying again.');
      }
      if (errorEvent || (payload && typeof payload === 'object' && 'error' in payload)) {
        throw new Error(errorMessage(payload, 'Niu reported an error during generation.'));
      }
      const choice = payload.choices?.[0];
      if (typeof choice?.finish_reason === 'string') finishReason = choice.finish_reason.slice(0,128);
      const deltaReasoning = reasoningText(choice?.delta);
      if (deltaReasoning) reasoning += deltaReasoning;
      content += responseText(choice?.delta?.content);
      applyUsage(payload.usage);
      onUpdate(result('streaming'));
    };

    try {
      while (!completed) {
        const chunk = await reader.read();
        buffered += decoder.decode(chunk.value, { stream: !chunk.done });
        let boundary = buffered.search(/\r?\n\r?\n/);
        while (boundary >= 0) {
          const event = buffered.slice(0, boundary);
          const separator = buffered.slice(boundary).match(/^\r?\n\r?\n/)?.[0].length ?? 2;
          buffered = buffered.slice(boundary + separator);
          consumeEvent(event);
          boundary = buffered.search(/\r?\n\r?\n/);
        }
        completed = chunk.done;
      }
      if (buffered.trim()) consumeEvent(buffered);
      if (!terminalReceived) throw new Error('The response stream ended before completion. Inspect the request before trying again.');
    } finally {
      if (!completed) void reader.cancel().catch(() => { /* Stream cancellation cleanup is best-effort. */ });
      reader.releaseLock();
    }
    const complete = result('complete');
    onUpdate(complete);
    return complete;
  } catch (cause) {
    const cancelled = signal.aborted || (cause instanceof DOMException && cause.name === 'AbortError');
    const failed = result(cancelled ? 'cancelled' : 'failed', cancelled ? null : cause instanceof Error ? cause.message : 'The request could not reach Niu.');
    onUpdate(failed);
    return failed;
  }
}

function pickCompatibleDraft(
  drafts: SavedChatDraft[],
  options: {
    requestedSession: string | null;
    requestedDraftId: string | null;
    startWithNewChat: boolean;
    trialModel: string | null;
    history: SavedComparison[];
  },
): SavedChatDraft | null {
  if (!drafts.length || options.startWithNewChat) return null;
  // BH1 (.145 / 404–407): A saved multi-model comparison draft (`models.length > 1`) is NEVER
  // implicitly hydrated on load, reload, back navigation, or catalog `Use`. Only explicit user
  // resume from the Drafts dialog (`explicit: true`) authorizes restoring multiple recipients.
  const isSingleModelDraft = (d: SavedChatDraft) => d.payload.models.length <= 1;

  if (options.requestedDraftId) {
    if (!isReadableDraftReference(options.requestedDraftId)) return null;
    const exact = drafts.find(
      d => d.reference === options.requestedDraftId && isSingleModelDraft(d),
    );
    if (!exact) return null;
    if (
      options.trialModel &&
      exact.payload.models.length === 1 &&
      exact.payload.models[0] !== options.trialModel
    ) {
      return null;
    }
    return exact;
  }
  if (options.requestedSession) {
    const matchedSession = options.history.find(
      item => item.id === options.requestedSession || item.reference === options.requestedSession,
    );
    if (!matchedSession) return null;
    return drafts.find(d => d.session_id === matchedSession.id && isSingleModelDraft(d)) ?? null;
  }
  if (options.trialModel) {
    // BH1 404: Explicit `Use` from a model (without `&draft=<id>`) ALWAYS starts a fresh blank
    // single-model editor while preserving all saved drafts untouched in the Drafts dialog.
    return null;
  }
  return drafts.find(d => d.session_id === null && isSingleModelDraft(d)) ?? null;
}

function formatDraftClockTime(iso: string, locale: string): string {
  const dt = new Date(iso);
  if (!Number.isFinite(dt.getTime())) return '';
  return new Intl.DateTimeFormat(locale === 'zh-CN' ? 'zh-CN' : 'en-US', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(dt);
}

function draftPreviewLine(draft: SavedChatDraft): string {
  const text = draft.payload.prompt.trim().replace(/\s+/g, ' ');
  if (text) return text;
  if (draft.payload.attachments.length > 0) {
    return draft.payload.attachments.map(a => a.name).join(', ');
  }
  const sys = draft.payload.settings.systemPrompt.trim().replace(/\s+/g, ' ');
  return sys;
}

function selectInitialComparison(
  items: SavedComparison[],
  draftList: ChatDraftListSnapshot | undefined,
  requestedSession: string | null,
  skipHistoryFallback: boolean,
): SavedComparison | null {
  // BI1 (.146 / 408): An explicit persisted conversation URL always resolves to that conversation,
  // even if stray query parameters were present before canonicalization.
  if (requestedSession) {
    return items.find(item => item.id === requestedSession || item.reference === requestedSession) ?? null;
  }
  if (skipHistoryFallback) return null;
  if (!draftList) return null;
  const latest = draftList.drafts.find(d => d.payload.models.length <= 1);
  if (latest) {
    if (latest.session_id) {
      const matched = items.find(item => item.id === latest.session_id || item.reference === latest.session_id);
      if (matched) return matched;
    }
    if (hasMeaningfulChatDraft(latest.payload)) return null;
  }
  return items[0] ?? null;
}

export default function PlaygroundView({ token, models, unverifiedModels = [], modelsLoading = false, modelsError = '', onRetryModels, initialScope }: {
  token: string;
  models: string[];
  unverifiedModels?: string[];
  modelsLoading?: boolean;
  modelsError?: string;
  onRetryModels?: () => Promise<void>;
  initialScope: Scope | null;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const { billingMode } = usePlatformCurrency();
  const { isMobile, setOpenMobile } = useSidebar();
  const location = useLocation();
  const comparisonController = useRef<AbortController | null>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  const transcriptContentRef = useRef<HTMLDivElement>(null);
  const composerDockRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLFormElement>(null);
  const followLatestRef = useRef(true);
  const lastProgrammaticScrollTopRef = useRef<number | null>(null);
  const lastObservedScrollTopRef = useRef(0);
  const lastObservedMaxScrollRef = useRef(0);
  const lastUserScrollGestureAtRef = useRef(0);
  const pendingScrollToLatestRef = useRef<'none' | 'auto' | 'smooth'>('none');
  const savedReceiptScrollTopRef = useRef<number | null>(null);
  const [showJumpToLatest, setShowJumpToLatest] = useState(false);
  const historyToggleRef = useRef<HTMLButtonElement>(null);
  const apiKeyTriggerRef = useRef<HTMLButtonElement>(null);
  const historyDialogOpener = useRef<HTMLButtonElement | null>(null);
  const archiveFromMobileHistory = useRef(false);
  const historyActionButtons = useRef(new Map<string, HTMLButtonElement>());
  function restoreHistoryFocus(event: Event) {
    event.preventDefault();
    const opener = historyDialogOpener.current;
    (opener?.isConnected ? opener : historyToggleRef.current)?.focus();
    historyDialogOpener.current = null;
  }
  const dashboard=useDashboardContext();
  const { chatKeys, workspace, workspaces, session } = dashboard;
  const organization = initialScope?.organizationId ?? '';
  const workspaceId = initialScope?.workspaceId ?? '';
  const { session: routeParamSession } = useParams<{ session?: string }>();
  const pathSession = useMemo(() => {
    if (routeParamSession) return routeParamSession;
    const match = /^\/generations\/([^/?#]+)\/?$/.exec(location.pathname);
    return match ? decodeURIComponent(match[1]) : null;
  }, [routeParamSession, location.pathname]);
  const requestedSession = pathSession ?? new URLSearchParams(location.search).get('session');
  const requestedDraftId = requestedSession ? null : (new URLSearchParams(location.search).get('draft')?.trim() || null);
  const startWithNewChat = requestedSession ? false : new URLSearchParams(location.search).get('new') === '1';
  const trialModel = requestedSession ? null : new URLSearchParams(location.search).get('model');
  const skipHistoryFallback = !requestedSession && (startWithNewChat || Boolean(trialModel) || Boolean(requestedDraftId));
  const selectionLocationKey = useRef(location.key);
  selectionLocationKey.current = location.key;
  const latestLocationRef = useRef(location);
  latestLocationRef.current = location;
  const historyEndpoint = `/api/v1/workspaces/${workspaceId}/chats`;
  const draftEndpoint = `/api/v1/workspaces/${workspaceId}/chats/drafts`;
  const cachedHistory = token ? peekQuery<{data:SavedComparison[]}>(token,historyEndpoint,{persist:true})?.data : undefined;
  const cachedDraftList = peekCachedDraftList(token, draftEndpoint);
  const initialSelection = cachedHistory
    ? selectInitialComparison(cachedHistory, cachedDraftList, requestedSession, skipHistoryFallback)
    : null;
  const initialSavedDraft = cachedDraftList
    ? pickCompatibleDraft(cachedDraftList.drafts, {
        requestedSession,
        requestedDraftId,
        startWithNewChat,
        trialModel,
        history: cachedHistory ?? [],
      })
    : null;
  const initialDraftPayload = initialSavedDraft?.payload ?? null;
  const customizedModels = useRef(Boolean(initialSelection || initialDraftPayload || trialModel));
  const modelSignature = models.join('\u0000');
  const modelAliases = useMemo(() => [...new Set(models)], [modelSignature]);
  const [selectedModels, setSelectedModels] = useState<string[]>(() => {
    if (initialDraftPayload) return initialDraftPayload.models;
    // BI1 (408): Reopening a historical comparison displays every prior reply while defaulting
    // the next-turn composer to a single model rather than a paid multi-model comparison.
    if (initialSelection) return singleFollowUpModels(initialSelection.results, modelAliases);
    return modelAliases.filter(model => !unverifiedModels.includes(model)).slice(0, 1);
  });
  const [modelPickerOpen, setModelPickerOpen] = useState(false);
  const [modelPickerInitialMode, setModelPickerInitialMode] = useState<'switch' | 'compare'>('switch');
  const modelPickerOpener = useRef<HTMLButtonElement | null>(null);
  const modelPickerFallback = useRef<HTMLButtonElement | null>(null);
  const savedPromptCaretRef = useRef<{ start: number; end: number } | null>(null);
  const restoreTextareaOnCloseRef = useRef(false);

  const capturePromptCaret = () => {
    const textarea = composerRef.current?.querySelector<HTMLTextAreaElement>('textarea');
    if (textarea) {
      savedPromptCaretRef.current = {
        start: textarea.selectionStart ?? textarea.value.length,
        end: textarea.selectionEnd ?? textarea.value.length,
      };
    }
  };

  const focusPromptAtSavedCaret = () => {
    const textarea = composerRef.current?.querySelector<HTMLTextAreaElement>('textarea');
    if (!textarea || textarea.disabled) return null;
    textarea.focus({ preventScroll: true });
    const caret = savedPromptCaretRef.current;
    if (caret && typeof textarea.setSelectionRange === 'function') {
      const len = textarea.value.length;
      const start = Math.max(0, Math.min(caret.start, len));
      const end = Math.max(start, Math.min(caret.end, len));
      textarea.setSelectionRange(start, end);
    }
    return textarea;
  };

  const openModelPicker = (
    event: { currentTarget: HTMLButtonElement; detail?: number },
    mode: 'switch' | 'compare' = 'switch',
  ) => {
    capturePromptCaret();
    modelPickerOpener.current = event.currentTarget;
    const textarea = composerRef.current?.querySelector<HTMLTextAreaElement>('textarea');
    // Returning to the prompt editor at its original caret avoids trapping pointer users on BUTTON
    // after Esc/Cancel while keeping pure keyboard trigger return (detail === 0) accessible.
    restoreTextareaOnCloseRef.current = Boolean(textarea && !textarea.disabled && (event.detail ?? 1) > 0);
    setModelPickerInitialMode(mode);
    setModelQuery('');
    setModelPickerOpen(true);
  };
  const [apiSettingsOpen, setApiSettingsOpen] = useState(false);
  const [quickKeyDialogOpen, setQuickKeyDialogOpen] = useState(false);
  const quickKey = useQuickKeyProvisioner();
  const availableKeys=useGenerationKeys(dashboard,apiSettingsOpen);
  const [chatSettingsOpen, setChatSettingsOpen] = useState(false);
  const [settingsSaving, setSettingsSaving] = useState(false);
  const [settingsSaveError, setSettingsSaveError] = useState('');
  const [modelQuery, setModelQuery] = useState('');
  const [modelCategory, setModelCategory] = useState('all');
  const [promptCategory, setPromptCategory] = useState<(typeof promptCategories)[number]['id']>('all');
  const [systemPrompt, setSystemPrompt] = useState(() => initialDraftPayload?.settings.systemPrompt ?? initialSelection?.settings?.systemPrompt ?? '');
  const [prompt, setPrompt] = useState(() => initialDraftPayload?.prompt ?? '');
  const attachmentInput = useRef<HTMLInputElement>(null);
  const attachmentGeneration = useRef(0);
  useEffect(() => () => {attachmentGeneration.current += 1;}, [token, organization, workspaceId, session?.operator?.id]);
  const [attachments, setAttachments] = useState<Array<{name: string; type: string; content: string}>>(() => initialDraftPayload?.attachments ?? []);
  async function addAttachments(files: FileList | null) {
    if (!draft.ready) return;
    if (!files || running || !hasUsableKey) return;
    const generation = attachmentGeneration.current;
    if (attachments.length + files.length > 4) { setError('Attach up to four files.'); return; }
    for (const file of Array.from(files)) {
      if (file.size > 4 * 1024 * 1024) { setError(uiF('{0} exceeds 4 MB.', [file.name])); continue; }
      const image = ['image/png', 'image/jpeg', 'image/webp'].includes(file.type);
      const text = file.type.startsWith('text/') || /\.(txt|md|csv|json|js|ts|py|html|css)$/i.test(file.name);
      if (!image && !text) { setError(uiF('{0}: use PNG, JPEG, WebP, or a text file.', [file.name])); continue; }
      try {
      const content = image ? await new Promise<string>((resolve, reject) => { const reader = new FileReader(); reader.onload = () => resolve(String(reader.result)); reader.onerror = reject; reader.readAsDataURL(file); }) : await file.text();
      if (generation !== attachmentGeneration.current) return;
      setAttachments(current => [...current, {name: file.name, type: image ? 'image' : 'text', content}].slice(0, 4));
      draft.markEdited();
      } catch { if (generation !== attachmentGeneration.current) return; setError(uiF('Could not read {0}. Try attaching it again.', [file.name])); }
    }
    if (attachmentInput.current) attachmentInput.current.value = '';
  }
  const [maxTokens, setMaxTokens] = useState<number | null>(() => initialDraftPayload?.settings.maxTokens ?? initialSelection?.settings?.maxTokens ?? null);
  const [temperature, setTemperature] = useState(() => initialDraftPayload?.settings.temperature ?? initialSelection?.settings?.temperature ?? defaultTemperature);
  const [temperatureEnabled, setTemperatureEnabled] = useState(() => {
    const initial = initialDraftPayload?.settings.temperature ?? initialSelection?.settings?.temperature;
    return initial !== undefined && initial !== defaultTemperature;
  });
  const [logPayloads, setLogPayloads] = useState(() => initialDraftPayload?.settings.logPayloads ?? initialSelection?.settings?.logPayloads ?? true);
  const [selectedKeyId, setSelectedKeyId] = useState(() => initialDraftPayload?.keyId ?? '');
  const [draftsDialogOpen, setDraftsDialogOpen] = useState(false);
  const draftsDialogOpener = useRef<HTMLButtonElement | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [results, setResults] = useState<ComparisonResult[] | null>(() => initialSelection?.results ?? null);
  const [history, setHistory] = useState<SavedComparison[]>(cachedHistory??[]);
  const [activeComparisonId, setActiveComparisonId] = useState<string | null>(() => initialSelection?.id ?? null);
  const activeComparisonIdRef = useRef<string | null>(activeComparisonId);
  activeComparisonIdRef.current = activeComparisonId;
  const submittingComparisonRef = useRef(false);
  const canonicalConversationPathRef = useRef<string | null>(
    isReadableChatReference(initialSelection?.reference)
      ? `/generations/${encodeURIComponent(initialSelection.reference)}`
      : null,
  );
  const previousHistoryIdentityRef = useRef<string>('');
  const [historyErrorKind, setHistoryErrorKind] = useState<'none' | 'transient' | 'unavailable'>('none');
  const [chargeReceipt, setChargeReceipt] = useState<{
    result: ComparisonResult;
    breakdown: CustomerChargeBreakdown | null;
    loading: boolean;
    error: string;
  } | null>(null);
  const chargeReceiptOpener = useRef<HTMLButtonElement | null>(null);
  const chargeReceiptController = useRef<AbortController | null>(null);
  const [copiedResponse, setCopiedResponse] = useState('');
  const [renamingChat, setRenamingChat] = useState<SavedComparison | null>(null);
  const [chatTitle, setChatTitle] = useState('');
  const [renaming, setRenaming] = useState(false);
  const [renameError, setRenameError] = useState('');
  const [deletingChat, setDeletingChat] = useState<SavedComparison | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState('');
  const [exporting, setExporting] = useState(false);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const [archivedChats, setArchivedChats] = useState<SavedComparison[]>([]);
  const [archiveLoading, setArchiveLoading] = useState(false);
  const [archiveError, setArchiveError] = useState('');
  const [archiveReadFailed, setArchiveReadFailed] = useState(false);
  const [archiveRevision, setArchiveRevision] = useState(0);
  const [archiveBusy, setArchiveBusy] = useState(false);

  const exportController = useRef<AbortController | null>(null);
  const sessionTitle = (item: SavedComparison) => item.title || item.prompt.split('\n')[0];

  const historyIdentity = `${token}\u0000${historyEndpoint}`;
  const historyScope = useRef(historyIdentity);
  historyScope.current = historyIdentity;
  useEffect(() => {
    setExporting(false);
    return () => { exportController.current?.abort(); exportController.current = null; };
  }, [historyIdentity]);
  async function exportComparison(item: SavedComparison) {
    if (exportController.current) return;
    const controller = new AbortController();
    const identity = historyIdentity;
    exportController.current = controller;
    setExporting(true); setError('');
    try {
      const response = await fetch(`${historyEndpoint}/${item.id}/export`, {
        headers: { authorization: `Bearer ${token}` }, signal: controller.signal,
      });
      if (!response.ok) throw new Error('Export unavailable');
      const exported = await response.json();
      if (exported?.format !== 'niu-chat' || exported.version !== 1 || !Array.isArray(exported.turns)) throw new Error('Invalid export');
      if (controller.signal.aborted || historyScope.current !== identity) return;
      const url = URL.createObjectURL(new Blob([JSON.stringify(exported, null, 2)], { type: 'application/json' }));
      const link = document.createElement('a'); link.href = url; link.download = 'niu-chat.json'; link.click();
      window.setTimeout(() => URL.revokeObjectURL(url), 0);
    } catch {
      if (!controller.signal.aborted && historyScope.current === identity) setError('Could not export this chat. Try again from its history menu.');
    } finally {
      if (exportController.current === controller) { exportController.current = null; setExporting(false); }
    }
  }
  useEffect(() => { setArchiveOpen(false); setArchivedChats([]); setArchiveError(''); setArchiveBusy(false); }, [historyIdentity]);
  useEffect(() => { if(new URLSearchParams(location.search).get('archived') === '1') setArchiveOpen(true); }, [location.search]);
  useEffect(() => {
    if (!archiveOpen) return;
    const controller = new AbortController();
    setArchiveLoading(true); setArchiveError(''); setArchiveReadFailed(false); setArchivedChats([]);
    fetch(`${historyEndpoint}?archived=true`, { headers: { authorization: `Bearer ${token}` }, signal: controller.signal })
      .then(response => responseData<SavedComparison[]>(response))
      .then(items => { if (!controller.signal.aborted) setArchivedChats(items); })
      .catch(() => { if (!controller.signal.aborted) { setArchiveReadFailed(true); setArchiveError('Could not load archived chats.'); } })
      .finally(() => { if (!controller.signal.aborted) setArchiveLoading(false); });
    return () => controller.abort();
  }, [archiveOpen, historyEndpoint, token, archiveRevision]);

  async function changeArchive(item: SavedComparison, archived: boolean) {
    if (archiveBusy || running) return;
    const identity = historyIdentity;
    setArchiveBusy(true); setArchiveError('');
    try {
      const response = await fetch(`${historyEndpoint}/${item.id}/archive`, {
        method: 'PUT', headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
        body: JSON.stringify({ archived }),
      });
      if (!response.ok) throw new Error('Archive update failed');
      invalidateForMutation(token,historyEndpoint,'PUT');
      if (historyScope.current !== identity) return;
      if (archived) {
        setHistory(items => items.filter(saved => saved.id !== item.id));
        if (activeComparisonId === item.id) {
          startNewComparison();
          if (location.pathname.startsWith('/generations/') || (requestedSession && (requestedSession === item.id || requestedSession === item.reference))) {
            const params = new URLSearchParams(location.search);
            params.delete('session');
            const query = params.toString();
            const basePath = location.pathname.startsWith('/generations/') ? '/generations' : location.pathname;
            navigate(`${basePath}${query ? `?${query}` : ''}${location.hash}`, { replace: true });
          }
        }
        setNotice('Chat archived.');
      } else {
        setArchivedChats(items => items.filter(saved => saved.id !== item.id));
        setHistory(items => [item, ...items.filter(saved => saved.id !== item.id)].sort((a,b) => b.createdAt-a.createdAt));
      }
    } catch {
      if (historyScope.current === identity) {
        if (archived) setError('Could not archive this chat. Try again from its history menu.');
        else setArchiveError('Could not restore this chat. Try again.');
      }
    } finally { if (historyScope.current === identity) setArchiveBusy(false); }
  }

  useEffect(() => { setDeletingChat(null); setDeleteError(''); }, [historyEndpoint, token]);
  const navigate=useNavigate();
  const [historyLoading, setHistoryLoading] = useState(true);
  const [historyError, setHistoryError] = useState('');
  const [historyRevision, setHistoryRevision] = useState(0);
  function applySavedDraftToComposer(savedItem: SavedChatDraft): ChatDraft {
    const saved = savedItem.payload;
    const requestedKey = new URLSearchParams(location.search).get('key');
    const restoredKey =
      workspaceKeys.find(key => key.id === requestedKey || key.slug === requestedKey)?.id ?? saved.keyId;
    setSelectedKeyId(restoredKey ?? '');
    const matched = savedItem.session_id
      ? history.find(item => item.id === savedItem.session_id || item.reference === savedItem.session_id)
      : undefined;
    if (matched) {
      openComparison(matched);
    } else {
      startNewComparison();
    }
    const nextModels = saved.models.length > 0 ? saved.models : trialModel ? [trialModel] : selectedModels;
    const availableNext = nextModels.filter(m => usableModels.includes(m));
    const hasUnavailableTarget = nextModels.length > 0 && availableNext.length < nextModels.length;
    customizedModels.current = true;
    setSelectedModels(availableNext);
    setPrompt(saved.prompt);
    setAttachments(saved.attachments);
    setSystemPrompt(saved.settings.systemPrompt);
    setMaxTokens(saved.settings.maxTokens);
    setTemperature(saved.settings.temperature);
    setTemperatureEnabled(saved.settings.temperature !== defaultTemperature);
    setLogPayloads(saved.settings.logPayloads);
    if (hasUnavailableTarget) {
      setNotice(
        uiT(
          'Some models in this draft are currently unavailable. Your message and attachments are preserved.',
          '该草稿中的部分模型当前不可用，原消息与附件已保留。',
        ),
      );
    }
    return {
      ...(restoredKey ? { keyId: restoredKey } : {}),
      sessionId: matched?.id ?? null,
      prompt: saved.prompt,
      models: nextModels,
      attachments: saved.attachments,
      settings: saved.settings,
    };
  }

  const draft = useChatDraft({
    token,
    endpoint: draftEndpoint,
    identity: JSON.stringify([token, organization, workspaceId, session?.operator?.id]),
    enabled: Boolean(token && organization && workspaceId && !historyLoading && !historyError),
    value: {
      ...(selectedKeyId ? { keyId: selectedKeyId } : {}),
      sessionId: activeComparisonId,
      prompt,
      models: selectedModels,
      attachments,
      settings: { systemPrompt, maxTokens, temperature, logPayloads },
    },
    restore: (drafts, options) => {
      if (options?.explicit && drafts[0]) {
        const chosen = drafts[0];
        const normalized = applySavedDraftToComposer(chosen);
        return { draft: chosen, normalizedPayload: normalized };
      }
      if (requestedSession) {
        const item = history.find(
          entry => entry.id === requestedSession || entry.reference === requestedSession,
        );
        if (!item) {
          startNewComparison();
          setError('This session is unavailable or you no longer have access.');
          return null;
        }
        const sessionDraft = drafts.find(d => d.session_id === item.id) ?? null;
        if (sessionDraft) {
          const normalized = applySavedDraftToComposer(sessionDraft);
          return { draft: sessionDraft, normalizedPayload: normalized };
        }
        openComparison(item);
        return null;
      }
      if (startWithNewChat) {
        // Explicit New opens an empty editor and preserves all prior unsent drafts on the server.
        startNewComparison();
        return null;
      }
      const compatible = pickCompatibleDraft(drafts, {
        requestedSession: null,
        requestedDraftId,
        startWithNewChat: false,
        trialModel,
        history,
      });
      if (compatible) {
        const normalized = applySavedDraftToComposer(compatible);
        return { draft: compatible, normalizedPayload: normalized };
      }
      if (!trialModel && !requestedDraftId && history[0]) {
        openComparison(history[0]);
      }
      return null;
    },
  });

  // BI1 (.146 / 408): Build the canonical conversation URL once the server assigns a readable
  // chat reference (`chat-...`), retiring `new`, `model`, `draft`, and `session` while keeping
  // workspace scope (when multi-workspace) and unrelated parameters/hash intact. Never places
  // internal UUIDs or prompt content in the URL.
  const buildCanonicalConversationUrl = (
    reference: string,
    currentLocation: { pathname: string; search: string; hash: string },
  ): string | null => {
    const isGenerationsRoute =
      currentLocation.pathname === '/generations' ||
      currentLocation.pathname.startsWith('/generations/');
    if (!isGenerationsRoute || !isReadableChatReference(reference)) return null;
    const query = new URLSearchParams(currentLocation.search);
    query.delete('new');
    query.delete('model');
    query.delete('draft');
    query.delete('session');
    const wsSeg = workspace ? workspacePathSegment(workspace, workspaces) : workspaceId;
    if (
      workspaces.length <= 1 &&
      wsSeg &&
      (query.get('workspace') === wsSeg || query.get('workspace') === workspaceId)
    ) {
      query.delete('workspace');
    }
    const nextSearch = query.toString();
    return `/generations/${encodeURIComponent(reference)}${nextSearch ? `?${nextSearch}` : ''}${currentLocation.hash}`;
  };

  const replaceWithCanonicalConversationUrl = (reference: string | null | undefined) => {
    if (!isReadableChatReference(reference)) return;
    const currentLocation = latestLocationRef.current;
    const nextUrl = buildCanonicalConversationUrl(reference, currentLocation);
    if (!nextUrl) return;
    canonicalConversationPathRef.current = `/generations/${encodeURIComponent(reference)}`;
    const currentUrl = `${currentLocation.pathname}${currentLocation.search}${currentLocation.hash}`;
    if (currentUrl !== nextUrl) {
      navigate(nextUrl, { replace: true });
    }
  };

  // BH1 (.145 / 404–407) + BI1 (.146 / 408): Synchronize `?draft=<readable-reference>` ONLY
  // for active single-model unsent drafts on `/generations` (never an internal UUID!).
  // Strictly suppressed once a submission starts or a conversation is active/canonicalized so
  // an earlier render can NEVER overwrite `/generations/chat-...` back to `/generations?model=...`.
  const syncSingleModelDraftUrl = (readableRef: string | null) => {
    if (
      submittingComparisonRef.current ||
      activeComparisonIdRef.current !== null ||
      canonicalConversationPathRef.current !== null
    ) {
      return;
    }
    const currentLocation = latestLocationRef.current;
    if (currentLocation.pathname.startsWith('/generations/chat-')) return;
    const isUnsentGenerationsUrl =
      currentLocation.pathname === '/generations' ||
      currentLocation.pathname.endsWith('/playground');
    if (!isUnsentGenerationsUrl) return;
    const params = new URLSearchParams(currentLocation.search);
    const currentUrlDraft = params.get('draft')?.trim() || null;
    const safeRef = isReadableDraftReference(readableRef) ? readableRef : null;
    if (currentUrlDraft === safeRef) return;
    if (safeRef) {
      params.set('draft', safeRef);
      params.delete('new');
    } else {
      params.delete('draft');
    }
    const nextSearch = params.toString();
    const nextUrl = `${currentLocation.pathname}${nextSearch ? `?${nextSearch}` : ''}${currentLocation.hash}`;
    navigate(nextUrl, { replace: true });
  };

  useEffect(() => {
    if (!draft.ready) return;
    if (
      submittingComparisonRef.current ||
      activeComparisonIdRef.current !== null ||
      activeComparisonId !== null ||
      canonicalConversationPathRef.current !== null ||
      location.pathname.startsWith('/generations/chat-')
    ) {
      return;
    }
    const desiredRef =
      draft.activeDraftReference && selectedModels.length === 1 && !activeComparisonId
        ? draft.activeDraftReference
        : null;
    syncSingleModelDraftUrl(desiredRef);
  }, [
    draft.ready,
    draft.activeDraftReference,
    selectedModels.length,
    activeComparisonId,
    location.pathname,
    location.search,
    location.hash,
    navigate,
  ]);
  useEffect(() => {
    const controller = new AbortController();
    const restoringLocationKey = location.key;
    const sameIdentityRetry = previousHistoryIdentityRef.current === historyIdentity;
    previousHistoryIdentityRef.current = historyIdentity;
    const cached=token ? peekQuery<{data:SavedComparison[]}>(token,historyEndpoint,{persist:true})?.data : undefined;
    const cachedDrafts=peekCachedDraftList(token, draftEndpoint);
    if (!sameIdentityRetry) {
      setHistory(cached??[]);
      setHistoryLoading(!cached);
      setHistoryError('');
      setHistoryErrorKind('none');
      setSettingsSaving(false);
      setSettingsSaveError('');
      const cachedSelection=cached ? selectInitialComparison(cached,cachedDrafts,requestedSession,skipHistoryFallback) : null;
      if(cachedSelection){
        openComparison(cachedSelection);
        const matchedDraft = !requestedSession && !startWithNewChat && !requestedDraftId
          ? cachedDrafts?.drafts.find(d => d.session_id === cachedSelection.id && d.payload.models.length <= 1)
          : undefined;
        if(matchedDraft){
          customizedModels.current=true;
          setSelectedModels(matchedDraft.payload.models);setPrompt(matchedDraft.payload.prompt);setAttachments(matchedDraft.payload.attachments);
          setSystemPrompt(matchedDraft.payload.settings.systemPrompt);setMaxTokens(matchedDraft.payload.settings.maxTokens);
          setTemperature(matchedDraft.payload.settings.temperature);setTemperatureEnabled(matchedDraft.payload.settings.temperature !== defaultTemperature);setLogPayloads(matchedDraft.payload.settings.logPayloads);
        }
      } else {
        setResults(null);
        setActiveComparisonId(null);
        activeComparisonIdRef.current = null;
        canonicalConversationPathRef.current = null;
      }
    } else {
      // BI1 (411): Retrying the same scope must keep any already-visible result intact.
      setHistoryLoading(current => current && !results);
    }
    if (!token || !organization || !workspaceId) return;
    const draftPromise = prefetchChatDrafts(token, draftEndpoint, controller.signal).catch(() => undefined);
    cachedKeyGet<{data:SavedComparison[]}>(token,historyEndpoint,{signal:controller.signal,persist:true,force:true})
      .then(response => response.data)
      .then(async items => {
        if (controller.signal.aborted) return;
        if (requestedSession && !items.some(item => item.id === requestedSession || item.reference === requestedSession)) {
          const response = await fetch(`${historyEndpoint}/${encodeURIComponent(requestedSession)}`, {
            headers: { authorization: `Bearer ${token}` }, signal: controller.signal,
          });
          if (response.ok) {
            const saved = await responseData<SavedComparison>(response);
            if (saved && (saved.id === requestedSession || saved.reference === requestedSession)) items.push(saved);
            else throw Object.assign(new Error('Invalid saved conversation response'), { status: 502 });
          } else if (response.status === 401 || response.status === 403 || response.status === 404) {
            throw Object.assign(new Error('This session is unavailable or you no longer have access.'), {
              status: response.status,
            });
          } else {
            throw Object.assign(new Error('Could not load saved conversation'), { status: response.status });
          }
        }
        // One-time migration of history created by the former browser-only implementation.
        // Remove that copy only after PostgreSQL has acknowledged every imported record.
        let hasLegacy = false;
        try {
          for (let index = 0; index < localStorage.length; index += 1) {
            if (localStorage.key(index)?.startsWith('niu.chat.v1:')) { hasLegacy = true; break; }
          }
        } catch { /* Cache is optional. */ }
        if (hasLegacy) {
          const actor = session?.operator?.id ?? Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token))), byte => byte.toString(16).padStart(2, '0')).join('');
          const legacyKey = `niu.chat.v1:${JSON.stringify([organization, workspaceId, actor])}`;
          let legacy: { history?: SavedComparison[] } | null = null;
          try { legacy = JSON.parse(localStorage.getItem(legacyKey) ?? 'null'); } catch { /* Cache is optional. */ }
          if (Array.isArray(legacy?.history)) {
            for (const item of legacy.history) {
              if (controller.signal.aborted) return;
              if (items.some(saved => saved.id === item.id)) continue;
              await saveComparison(item);
              items.push(item);
            }
            try { localStorage.removeItem(legacyKey); } catch { /* Server copy is authoritative. */ }
          }
        }
        await draftPromise;
        if (controller.signal.aborted) return;
        const restoreResults = (results: ComparisonResult[]) => results.map(result =>
          result.phase === 'connecting' || result.phase === 'streaming'
            ? { ...result, phase: 'cancelled' as const } : result);
        const restored = items.map(item => ({ ...item, results: restoreResults(item.results),
          turns: item.turns?.map(turn => ({ ...turn, results: restoreResults(turn.results) })),
        }));
        setHistory(restored);
        setHistoryError('');
        setHistoryErrorKind('none');
        // History may finish after the user has selected another session or a new chat.
        if (selectionLocationKey.current !== restoringLocationKey) return;
        const latestDraftList=peekCachedDraftList(token, draftEndpoint);
        const initial=selectInitialComparison(restored,latestDraftList,requestedSession,skipHistoryFallback);
        if(initial) {
          openComparison(initial);
          const matchedDraft = !requestedSession && !startWithNewChat && !requestedDraftId
            ? latestDraftList?.drafts.find(d => d.session_id === initial.id && d.payload.models.length <= 1)
            : undefined;
          if(matchedDraft){
            customizedModels.current=true;
            setSelectedModels(matchedDraft.payload.models);setPrompt(matchedDraft.payload.prompt);setAttachments(matchedDraft.payload.attachments);
            setSystemPrompt(matchedDraft.payload.settings.systemPrompt);setMaxTokens(matchedDraft.payload.settings.maxTokens);
            setTemperature(matchedDraft.payload.settings.temperature);setTemperatureEnabled(matchedDraft.payload.settings.temperature !== defaultTemperature);setLogPayloads(matchedDraft.payload.settings.logPayloads);
          }
          const isGenerationsRoute = location.pathname === '/generations' || location.pathname.startsWith('/generations/');
          const canonicalSession = initial.reference ?? (requestedSession ? initial.id : null);
          if (isGenerationsRoute && canonicalSession && (requestedSession || initial.reference)) {
            if (isReadableChatReference(canonicalSession)) {
              replaceWithCanonicalConversationUrl(canonicalSession);
            } else {
              const query = new URLSearchParams(location.search);
              query.delete('session');
              query.delete('new');
              query.delete('model');
              query.delete('draft');
              const wsSeg = workspace ? workspacePathSegment(workspace, workspaces) : workspaceId;
              if (workspaces.length <= 1 && wsSeg && (query.get('workspace') === wsSeg || query.get('workspace') === workspaceId)) {
                query.delete('workspace');
              }
              const nextSearch = query.toString();
              const nextUrl = `/generations/${encodeURIComponent(canonicalSession)}${nextSearch ? `?${nextSearch}` : ''}${location.hash}`;
              if (`${location.pathname}${location.search}${location.hash}` !== nextUrl) {
                navigate(nextUrl, { replace: true });
              }
            }
          } else if (requestedSession && initial.reference && requestedSession !== initial.reference) {
            const query = new URLSearchParams(location.search);
            query.set('session', initial.reference);
            query.delete('new');
            query.delete('model');
            query.delete('draft');
            navigate(`${location.pathname}?${query}${location.hash}`, {replace:true});
          }
        }
        else if(requestedSession&&!startWithNewChat){
          startNewComparison();
          setHistoryErrorKind('unavailable');
          setError('This session is unavailable or you no longer have access.');
        }
      })
      .catch(reason => {
        clearPrefetchedChatDrafts(token, draftEndpoint);
        if (controller.signal.aborted) return;
        const status =
          reason && typeof reason === 'object' && 'status' in reason
            ? Number((reason as { status?: unknown }).status)
            : null;
        if (status === 401 || status === 403 || status === 404) {
          setHistoryErrorKind('unavailable');
          if (requestedSession) {
            startNewComparison();
            setError('This session is unavailable or you no longer have access.');
          } else {
            setHistoryError('Could not load chat history.');
          }
          return;
        }
        // BI1 (411): Temporary interruption keeps any visible result and triggers automatic recovery.
        setHistoryErrorKind('transient');
        setHistoryError('Could not load chat history.');
      })
      .finally(() => { if (!controller.signal.aborted) setHistoryLoading(false); });
    return () => controller.abort();
  }, [token, historyEndpoint, session?.operator?.id, historyRevision]);

  // BI1 (.146 / 411): Automatically recover a persisted conversation after a temporary interruption
  // when connectivity returns or after a short backoff — never sending a provider request or charge,
  // and never retrying lost authorization (401/403/404).
  useEffect(() => {
    if (historyErrorKind !== 'transient' || !token || !organization || !workspaceId) return;
    const retryNow = () => setHistoryRevision(value => value + 1);
    const delayMs = requestedSession ? 1500 : 4000;
    const timer = requestedSession ? window.setTimeout(retryNow, delayMs) : null;
    window.addEventListener('online', retryNow);
    return () => {
      if (timer !== null) window.clearTimeout(timer);
      window.removeEventListener('online', retryNow);
    };
  }, [historyErrorKind, historyRevision, requestedSession, token, organization, workspaceId]);


  async function closeChatSettings() {
    if (settingsSaving) return;
    if (draft.loadFailed) {setChatSettingsOpen(false);return;}
    if (!validMaxTokens(maxTokens) || !Number.isFinite(temperature) || temperature < 0 || temperature > 2) return;
    if (draft.hasUnsavedChanges()) {
      await draft.flush();
    }
    const existing = history.find(item => item.id === activeComparisonId);
    const settings = {systemPrompt, maxTokens, temperature, logPayloads};
    if (!existing || JSON.stringify(existing.settings) === JSON.stringify(settings)) {setChatSettingsOpen(false);return;}
    const identity = historyScope.current;
    setSettingsSaving(true);setSettingsSaveError('');
    try {
      const updated = {...existing, settings};
      await saveComparison(updated);
      if (historyScope.current === identity) {setHistory(items => items.map(item => item.id === updated.id ? updated : item));setChatSettingsOpen(false);}
    } catch {
      if (historyScope.current === identity) setSettingsSaveError('Could not save chat settings. Your changes are still here.');
    } finally {if (historyScope.current === identity) setSettingsSaving(false);}
  }

  useEffect(()=>{
    if(token&&organization&&workspaceId&&!historyLoading&&!historyError)primeQuery(token,historyEndpoint,{data:history},{persist:true});
  },[token,historyEndpoint,history,historyLoading,historyError]);
  async function saveComparison(item: SavedComparison) {
    const response = await fetch(`${historyEndpoint}/${item.id}`, {
      method: 'PUT', headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json' },
      body: JSON.stringify(item),
    });
    if (!response.ok) throw new Error('Could not save this chat. Check your connection and try again.');
    invalidateForMutation(token,historyEndpoint,'PUT');
    const receipt = await response.json();
    if (typeof receipt.reference === 'string' && /^chat-[1-9][0-9]{0,18}$/.test(receipt.reference)) item.reference = receipt.reference;
  }

  const workspaceRoot = workspace
    ? `/workspaces/${workspacePathSegment(workspace, workspaces)}`
    : '/workspaces/default';
  const sessionKeys = chatKeys.filter(key => key.organizationId === organization && key.projectId === workspaceId);
  const keysPath = workspaceId ? `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/keys` : '';
  const [workspaceKeys, setWorkspaceKeys] = useState<Array<{id: string; slug?: string; name: string; allowed_models?: string[]; revoked: boolean; expired: boolean}>>([]);
  const [keyLoadError, setKeyLoadError] = useState('');
  const [workspaceKeysReady, setWorkspaceKeysReady] = useState(false);
  const [workspaceKeysLoading, setWorkspaceKeysLoading] = useState(false);
  useEffect(() => {
    setWorkspaceKeys([]); setWorkspaceKeysReady(false); setWorkspaceKeysLoading(false); setKeyLoadError('');
  }, [token, organization, workspaceId]);
  useEffect(() => {
    if (!token || !organization || !workspaceId) return;
    if (workspaceKeysReady && !apiSettingsOpen) return;
    const controller = new AbortController();
    setKeyLoadError(''); setWorkspaceKeysLoading(true);
    fetch(keysPath, { headers: { authorization: `Bearer ${token}` }, signal: controller.signal })
      .then(async response => { if (!response.ok) throw new Error('Could not load API keys. Reopen this menu to retry.'); return response.json(); })
      .then(value => { if (!controller.signal.aborted) { setWorkspaceKeys(value.data.filter((key: {revoked: boolean; expired: boolean; invocation_allowed?: boolean}) => !key.revoked && !key.expired && key.invocation_allowed !== false)); setWorkspaceKeysReady(true); } })
      .catch(error => { if (!controller.signal.aborted) setKeyLoadError(error.message); })
      .finally(() => { if (!controller.signal.aborted) setWorkspaceKeysLoading(false); });
    return () => controller.abort();
  }, [apiSettingsOpen, token, organization, workspaceId, keysPath]);
  // Saved metadata owns slugs and availability; issued secrets are loading hints.
  const keyChoices = [...workspaceKeys, ...sessionKeys.filter(key => !workspaceKeysReady && !workspaceKeys.some(saved => saved.id === key.id))];
  const noAvailableKeys = workspaceKeysReady && !keyLoadError && !availableKeys.loading && !availableKeys.error && keyChoices.length === 0 && availableKeys.keys.length === 0;
  const selectedKey = sessionKeys.find(key => key.id === selectedKeyId);
  const managedKey = workspaceKeys.find(key => key.id === selectedKeyId);
  const preferredKey = new URLSearchParams(location.search).get('key');
  const requestedKeyMissing = Boolean(workspaceKeysReady && !availableKeys.loading && !keyLoadError && !availableKeys.error && preferredKey && !workspaceKeys.some(key => key.id === preferredKey || key.slug === preferredKey));
  const keyBlocked = requestedKeyMissing || Boolean(draft.ready && workspaceKeysReady && !availableKeys.loading && selectedKeyId && !keyChoices.some(key=>key.id===selectedKeyId));
  // P0 .79 (W1 213–214 / V1 206 / S1 185): Signed-in entitled workspace members with zero
  // active workspace API keys invoke models directly via their current workspace session
  // without creating or storing an API key. Workspaces that have active keys (or while keys
  // are still loading for a workspace with active keys) keep the standard key picker flow.
  const zeroKnownKeys = Boolean(
    noAvailableKeys ||
      (workspace?.active_key_count === 0 && !keyLoadError && !availableKeys.error),
  );
  const usingWorkspaceSession = Boolean(
    zeroKnownKeys &&
    !keyBlocked &&
    !managedKey &&
    !selectedKey &&
    token &&
    organization &&
    workspaceId &&
    session?.permissions.write !== false,
  );
  const videoKey = useWorkspaceVideo(dashboard.token ? dashboard : { ...dashboard, token }, managedKey?.id, workspaceKeysReady ? workspaceKeys : null);
  function rateDetailsForModel(alias: string): ModelRateDetails {
    const model = dashboard.models?.find(item => item.id === alias);
    if ((!managedKey && !usingWorkspaceSession) || !model?.billing_source) {
      return { unitLabel: null, rateLine: null, fullLine: null };
    }
    if (model.billing_source === 'own_api_key') {
      const text = uiT('No Niu charge');
      return { unitLabel: null, rateLine: text, fullLine: text };
    }
    const units = model.customer_unit_pricing;
    const price = model.customer_pricing;
    const tariff = units && (billingMode === 'credits' || !price) ? units : price;
    if (!tariff || tariff.prompt_rate == null || tariff.completion_rate == null) {
      const text = uiT("Rate unavailable", "费率暂不可用");
      return { unitLabel: null, rateLine: text, fullLine: text };
    }
    const extraCharges = requestCharges(tariff);
    const isZeroTariff =
      tariff.prompt_rate === '0' &&
      tariff.completion_rate === '0' &&
      !tariff.context_tiers?.length &&
      extraCharges.length === 0;
    if (isZeroTariff) {
      const text = uiT('No charge in this workspace', '本工作空间不扣款');
      return { unitLabel: null, rateLine: text, fullLine: text };
    }
    const amount = (rate: string) => 'unit_name' in tariff
      ? formatExactUnitAtoms(rate, tariff.unit_name, tariff.display_precision)
      : money(rate, tariff.currency);
    if (!tariff.context_tiers?.length && extraCharges.length === 0) {
      const unitLabel = uiT('Per 1M tokens', '每百万 Token');
      const rateLine = uiF('Input {0} · Output {1}', [
        amount(tariff.prompt_rate),
        amount(tariff.completion_rate),
      ]);
      return {
        unitLabel,
        rateLine,
        fullLine: `${unitLabel} · ${rateLine}`,
      };
    }
    const parts = tariff.context_tiers?.length ? [uiT("Context tiers")] : [
      amount(tariff.prompt_rate) + uiT("/M input tokens"),
      amount(tariff.completion_rate) + uiT("/M output tokens"),
    ];
    for (const charge of extraCharges) parts.push(uiT(charge.label) + ' · ' + charge.amount);
    const fullLine = parts.join(' · ');
    return { unitLabel: null, rateLine: fullLine, fullLine };
  }
  function trialRate(alias: string) {
    return rateDetailsForModel(alias).fullLine;
  }
  const singleTrialRate = selectedModels.length === 1 ? trialRate(selectedModels[0]) : null;
  const billingSources = selectedModels.map(alias => dashboard.models?.find(model => model.id === alias)?.billing_source);
  const billingSummary = !managedKey && !usingWorkspaceSession
    ? uiT("Usage is billed according to the workspace of your API key. Choose a saved workspace key to see how usage is billed.")
    : selectedModels.length === 0
      ? uiT("Choose a model below to start chatting.", "请在下方选择模型后开始对话。")
      : billingSources.some(source => !source)
        ? uiT("Billing information is unavailable for one or more selected models. Refresh the model catalog or ask your administrator before sending.")
        : billingSources.every(source => source === 'own_api_key')
          ? uiT("No Niu charge")
          : billingSources.every(source => source === 'niu_credits')
            ? uiT("Usage is charged to your Niu credits at the applicable model prices.")
            : uiT("Workspace charges vary by model.");
  const allowedModels = managedKey?.allowed_models ?? selectedKey?.allowedModels;
  const usableModels = useMemo(() => allowedModels && !allowedModels.includes('*')
    ? modelAliases.filter(model => allowedModels.includes(model))
    : modelAliases, [modelAliases, allowedModels]);
  const apiKey = managedKey || usingWorkspaceSession ? token : selectedKey?.token ?? '';
  const chatEndpoint = '/v1/chat/completions';
  const keyIds = keyChoices.map(key => key.id).join('\u0000') + '\u0000' + workspaceKeys.map(key => key.slug ?? '').join('\u0000');
  const hasUsableKey = Boolean(
    (!keyBlocked && managedKey && workspaceKeysReady && !keyLoadError && session?.permissions.write !== false) ||
    usingWorkspaceSession,
  );
  useEffect(() => {
    const resolved = workspaceKeys.find(key => key.slug === preferredKey || key.id === preferredKey);
    const preferred = resolved?.id ?? preferredKey;
    if (preferred && keyChoices.some(key => key.id === preferred)) {
      setSelectedKeyId(preferred);
      if (resolved?.slug && preferredKey !== resolved.slug) {
        const next = new URLSearchParams(location.search);
        next.set('key', resolved.slug);
        navigate({ pathname: location.pathname, search: next.toString(), hash: location.hash }, { replace: true });
      }
    } else if (!preferredKey && draft.ready && !selectedKeyId) setSelectedKeyId(keyChoices[0]?.id ?? '');
  }, [preferredKey, keyIds, draft.ready, selectedKeyId]);

  const draftNavigation = useDraftNavigation({
    hasUnsavedChanges: () => Boolean((prompt.trim() || attachments.length > 0) && draft.hasUnsavedChanges()),
    flush: () => draft.flush(),
    shouldBlock: ({ currentLocation, nextLocation }) => (currentLocation.pathname !== nextLocation.pathname || currentLocation.search !== nextLocation.search)
      && !((currentLocation.pathname === '/generations' || currentLocation.pathname.startsWith('/generations/chat-')) && (nextLocation.pathname === '/generations' || nextLocation.pathname.startsWith('/generations/chat-')) && !new URLSearchParams(nextLocation.search).has('video-session') && new URLSearchParams(nextLocation.search).get('new') !== 'video'),
  });
  useNewChatAction(startWithNewChat, draft, workspaceKeys, startNewComparison);


  useEffect(() => {
    const preferred = trialModel;
    if (!preferred || !usableModels.includes(preferred)) return;
    customizedModels.current = true;
    setSelectedModels(current => startWithNewChat
      ? [preferred]
      : current.includes(preferred) ? current
      : [preferred]);
  }, [trialModel, usableModels]);

  useEffect(() => {
    if (modelsLoading || modelsError) return;
    setSelectedModels(current => {
      if (!customizedModels.current) return usableModels.filter(model => !unverifiedModels.includes(model)).slice(0, 1);
      const available = current.filter(model => usableModels.includes(model));
      return available;
    });
  }, [usableModels, selectedKeyId, modelsLoading, modelsError, unverifiedModels.join('\u0000')]);

  const comparisonGeneration = useRef(0);
  useEffect(() => () => {
    comparisonGeneration.current += 1;
    comparisonController.current?.abort();
  }, [historyIdentity]);

  function startNewComparison() {
    comparisonGeneration.current += 1;
    attachmentGeneration.current += 1;
    submittingComparisonRef.current = false;
    activeComparisonIdRef.current = null;
    canonicalConversationPathRef.current = null;
    followLatestRef.current = true;
    lastProgrammaticScrollTopRef.current = null;
    lastObservedScrollTopRef.current = 0;
    lastObservedMaxScrollRef.current = 0;
    pendingScrollToLatestRef.current = 'none';
    setShowJumpToLatest(false);
    if (attachmentInput.current) attachmentInput.current.value = '';
    comparisonController.current?.abort();
    if (transcriptRef.current) transcriptRef.current.scrollTop = 0;
    setPrompt('');
    setAttachments([]);
    setSystemPrompt('');
    setMaxTokens(null);
    setTemperature(defaultTemperature);
    setTemperatureEnabled(false);
    setPromptCategory('all');
    setResults(null);
    setNotice('');
    setError('');
    setActiveComparisonId(null);
    setRunning(false);
    // BF1 (397–399): Never carry multi-model comparison into an unrelated new chat.
    setSelectedModels(current => (current.length > 1 ? current.slice(0, 1) : current));
  }

  useEffect(() => {
    if (!requestedSession || startWithNewChat || historyLoading) return;
    const current = history.find(item => item.id === activeComparisonId);
    if (current && (current.id === requestedSession || current.reference === requestedSession)) return;
    const matched = history.find(item => item.id === requestedSession || item.reference === requestedSession);
    if (matched) openComparison(matched);
  }, [requestedSession, startWithNewChat, historyLoading, history, activeComparisonId]);

  function openComparison(item: SavedComparison) {
    const isSwitchingConversation = activeComparisonIdRef.current !== item.id;
    comparisonGeneration.current += 1;
    attachmentGeneration.current += 1;
    submittingComparisonRef.current = false;
    activeComparisonIdRef.current = item.id;
    canonicalConversationPathRef.current = isReadableChatReference(item.reference)
      ? `/generations/${encodeURIComponent(item.reference)}`
      : null;
    if (attachmentInput.current) attachmentInput.current.value = '';
    if (running) comparisonController.current?.abort();
    setRunning(false);
    setActiveComparisonId(item.id);
    setPrompt('');
    setAttachments([]);
    setSystemPrompt(item.settings?.systemPrompt ?? '');
    setMaxTokens(item.settings?.maxTokens ?? null);
    const restoredTemp = item.settings?.temperature ?? defaultTemperature;
    setTemperature(restoredTemp);
    setTemperatureEnabled(item.settings?.temperature !== undefined && restoredTemp !== defaultTemperature);
    setLogPayloads(item.settings?.logPayloads ?? true);
    customizedModels.current = true;
    // BI1 (408): Display all prior replies in a historical comparison while defaulting the next
    // composer submission to a single model unless the user explicitly enters comparison mode.
    setSelectedModels(singleFollowUpModels(item.results, usableModels));
    setResults(item.results);
    setNotice('');
    setError('');
    // BK1 (.149 / 420–421): Direct open or reload without an explicit earlier turn hash
    // lands on the latest exchange; re-hydrating the already-open conversation must NEVER
    // hijack a reader who has scrolled up to read earlier turns.
    if (isSwitchingConversation) {
      const explicitEarlierHash = /^#generation-turn-(\d+)$/.exec(latestLocationRef.current.hash);
      const totalTurns = item.turns?.length ?? 1;
      if (explicitEarlierHash && Number(explicitEarlierHash[1]) < totalTurns) {
        followLatestRef.current = false;
        pendingScrollToLatestRef.current = 'none';
      } else {
        followLatestRef.current = true;
        pendingScrollToLatestRef.current = 'auto';
        setShowJumpToLatest(false);
      }
    }
  }

  function selectSingleModel(model: string) {
    if (!usableModels.includes(model)) return;
    const changed = selectedModels.length !== 1 || selectedModels[0] !== model;
    customizedModels.current = true;
    restoreTextareaOnCloseRef.current = true;
    setSelectedModels([model]);
    if (changed && (prompt.trim() || attachments.length > 0 || systemPrompt.trim())) {
      draft.markEdited();
    }
  }

  function applyComparisonModels(nextModels: string[]) {
    const clean = [...new Set(nextModels)]
      .filter(model => usableModels.includes(model))
      .slice(0, maxComparisonModels);
    if (clean.length === 0) return;
    const changed =
      clean.length !== selectedModels.length ||
      clean.some((model, idx) => selectedModels[idx] !== model);
    customizedModels.current = true;
    restoreTextareaOnCloseRef.current = true;
    setSelectedModels(clean);
    if (changed && (prompt.trim() || attachments.length > 0 || systemPrompt.trim())) {
      draft.markEdited();
    }
  }

  function exitComparison() {
    capturePromptCaret();
    const reducedModels = selectedModels.length > 1 ? selectedModels.slice(0, 1) : selectedModels;
    customizedModels.current = true;
    setSelectedModels(reducedModels);
    // BH1 (.145 / 407): Synchronously bind the readable draft reference and persist the narrowed
    // single-model scope IMMEDIATELY (zero typing debounce), aborting any earlier in-flight
    // multi-model PUT and using keepalive so a quick reload retains the 1-model document and can
    // never restore two destinations.
    if (draft.activeDraftReference && !activeComparisonId) {
      syncSingleModelDraftUrl(draft.activeDraftReference);
    }
    if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) {
      const reducedDraft: ChatDraft = {
        ...(selectedKeyId ? { keyId: selectedKeyId } : {}),
        sessionId: activeComparisonId,
        prompt,
        models: reducedModels,
        attachments,
        settings: { systemPrompt, maxTokens, temperature, logPayloads },
      };
      void draft.flushNow(reducedDraft, { keepalive: true });
    }
    scheduleSafeFocusReturn(() => focusPromptAtSavedCaret());
  }

  async function loadCharges(attemptIds: string[], signal?: AbortSignal) {
    if (!attemptIds.length) return new Map<string, RequestLedgerEntry>();
    const base = '/api/v1/workspaces/' + encodeURIComponent(workspaceId);
    const reads = await Promise.allSettled([...new Set(attemptIds)].map(async attemptId => {
      const response = await fetch(base + '/requests/' + encodeURIComponent(attemptId), { signal, headers: { authorization: 'Bearer ' + token } });
      const entry = await responseData<RequestLedgerEntry>(response);
      if (entry?.attempt_id !== attemptId) throw new Error('Request metadata did not match the generation.');
      return entry;
    }));
    const entries = reads.flatMap(read => read.status === 'fulfilled' ? [read.value] : []);
    if (!entries.length) throw new Error('Customer charges are not available yet.');
    return new Map(entries.map(entry => [entry.attempt_id, entry]));
  }

  async function handleQuickCreateKey() {
    if (!token || !organization || !workspaceId || session?.permissions.write === false) return;
    const created = await quickKey.run({
      token,
      organizationId: organization,
      workspaceId,
      rememberChatKey: dashboard.rememberChatKey,
      reloadWorkspaces: dashboard.reloadWorkspaces,
    });
    if (!created) return;
    setWorkspaceKeys(current => [created, ...current.filter(item => item.id !== created.id)]);
    setWorkspaceKeysReady(true);
    setKeyLoadError('');
    setSelectedKeyId(created.id);
    setQuickKeyDialogOpen(false);
    setApiSettingsOpen(false);
    const next = new URLSearchParams(location.search);
    next.set('key', created.slug || created.id);
    navigate({ pathname: location.pathname, search: next.toString(), hash: location.hash }, { replace: true });
    setNotice('Created “Playground” API key.');
  }

  async function compare(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault();
    if (comparisonController.current || running || settingsSaving || historyLoading
      || modelsLoading || modelsError
      || !hasUsableKey || !apiKey
      || !selectedModels.every(model => usableModels.includes(model))) return;
    if (!validMaxTokens(maxTokens)) { setChatSettingsOpen(true); return; }
    const submittedPrompt = prompt;
    setNotice('');
    setError('');
    if (!organization || !workspaceId || !submittedPrompt.trim() || selectedModels.length < minComparisonModels || selectedModels.length > maxComparisonModels) return;
    if (usableModels.length < minComparisonModels) {
      setApiSettingsOpen(true);
      return;
    }

    const prior = history.find(item => item.id === activeComparisonId);
    const previousTurns = prior ? prior.turns ?? [{ prompt: prior.prompt, results: prior.results, attachments: prior.attachments }] : [];
    if (previousTurns.length >= 100) { setError('This chat has reached 100 turns. Start a new chat to continue.'); return; }
    const comparisonId = prior?.id ?? (globalThis.crypto?.randomUUID?.() ?? String(Date.now()) + '-' + Math.random().toString(36).slice(2));
    const submitIdentity = historyScope.current;
    const startedAt = Date.now();
    const initialResults: ComparisonResult[] = selectedModels.map(model => ({
      model, content: '', elapsedMs: 0, promptTokens: null, completionTokens: null, totalTokens: null,
      attemptId: null, error: null, phase: 'connecting', customerChargeNanos: null, customerChargeStatus: 'unknown', customerChargeCurrency: null,
    }));
    const currentTurn = { prompt: submittedPrompt.trim(), results: initialResults, attachments };
    const saved: SavedComparison = { id: comparisonId, reference: prior?.reference, title: prior ? sessionTitle(prior) : undefined, prompt: submittedPrompt.trim(), results: initialResults, createdAt: prior?.createdAt ?? startedAt,
      turns: [...previousTurns, currentTurn], attachments, settings: { systemPrompt, maxTokens, temperature, logPayloads } };
    const generation = comparisonGeneration.current;
    const controller = new AbortController();
    comparisonController.current = controller;
    // BI1 (.146 / 408): Lock draft URL syncing synchronously BEFORE awaiting `draft.flush()`
    // so the draft save cannot write `?draft=...` over `/generations/chat-...`.
    submittingComparisonRef.current = true;
    // BK1 (.149 / 420): An intentional send always lands at the newly submitted exchange.
    followLatestRef.current = true;
    pendingScrollToLatestRef.current = 'auto';
    setShowJumpToLatest(false);
    let persistenceStarted = false;
    let draftConsumed = false;
    let consumedDraftTicket: { id: string; revision: number } | null = null;
    let pendingSnapshot: SavedComparison | null = null;
    let checkpoint: Promise<void> | null = null;
    let checkpointError: unknown;
    async function persistVisibleResults() {
      while (pendingSnapshot && generation === comparisonGeneration.current && !controller.signal.aborted) {
        const snapshot = pendingSnapshot;
        pendingSnapshot = null;
        await saveComparison(snapshot);
        if (generation !== comparisonGeneration.current || controller.signal.aborted) return;
        setResults(snapshot.results);
        setHistory(items => items.map(item => item.id === comparisonId ? snapshot : item));
      }
    }
    setRunning(true);
    try {
      // Stop must take effect while the composer draft is still saving, and a
      // stopped submission must not create a saved conversation for a prompt
      // that was never dispatched.
      if (draft.hasUnsavedChanges()) {
        await Promise.race([draft.flush(), abortSignalPromise(controller.signal)]);
      }
      if (generation !== comparisonGeneration.current) return;
      if (controller.signal.aborted) return;
      consumedDraftTicket = draft.captureTicket();
      // Keep one identity through startup, cancellation and final persistence.
      // Aborting a save itself would leave its commit outcome unknown.
      persistenceStarted = true;
      await saveComparison(saved);
      if (generation !== comparisonGeneration.current || controller.signal.aborted || historyScope.current !== submitIdentity) return;
      attachmentGeneration.current += 1;
      if (attachmentInput.current) attachmentInput.current.value = '';
      setPrompt('');
      setAttachments([]);
      draftConsumed = true;
      activeComparisonIdRef.current = comparisonId;
      setActiveComparisonId(comparisonId);
      setResults(initialResults);
      const initialSnapshot = { ...saved };
      setHistory(current => [initialSnapshot, ...current.filter(item => item.id !== comparisonId)]);
      // BI1 (.146 / 408): Replace the current tab URL ONCE with the server-assigned canonical
      // readable conversation reference, retiring `new`, `model`, `draft`, and `session`.
      replaceWithCanonicalConversationUrl(saved.reference);
      // BC1 (.138 / 378): Clear ONLY the exact draft and revision consumed by this explicit send.
      // Never write an empty draft, never delete other unsent drafts, and never erase newer edits.
      if (consumedDraftTicket) {
        await Promise.race([
          draft.consumeSentDraft(consumedDraftTicket),
          abortSignalPromise(controller.signal),
        ]);
      } else {
        draft.startFreshDraft();
      }
      if (generation !== comparisonGeneration.current || controller.signal.aborted) return;
      const updateResult = (next: ComparisonResult) => {
        saved.results = saved.results.map(result => result.model === next.model ? next : result);
        saved.turns = [...previousTurns, { ...currentTurn, results: saved.results }];
        if (generation !== comparisonGeneration.current) return;
        // Coalesce updates received during a write. Only show response text that
        // another browser can already recover from the saved conversation.
        if (checkpointError || (!(next.content || next.reasoning) && next.phase === 'streaming')) return;
        pendingSnapshot = { ...saved };
        if (!checkpoint) {
          checkpoint = persistVisibleResults().catch(cause => {
            checkpointError = cause;
          }).finally(() => { checkpoint = null; });
        }
      };
      const completed = await Promise.all(selectedModels.map(model => {
        const messages: ConversationMessage[] = systemPrompt.trim() ? [{ role: 'system', content: systemPrompt.trim() }] : [];
        messages.push(...branchMessages(previousTurns, model), userMessage(currentTurn));
        return runModel(model, apiKey, messages, maxTokens, temperatureEnabled ? temperature : undefined, controller.signal, updateResult, chatEndpoint, logPayloads, managedKey?.id, usingWorkspaceSession ? workspaceId : undefined);
      }));
      await checkpoint;
      if (checkpointError) throw checkpointError;
      saved.results = completed;
      saved.turns = [...previousTurns, { ...currentTurn, results: completed }];
      if (generation !== comparisonGeneration.current) return;
      if (controller.signal.aborted) {
        return;
      }
      const attemptIds = completed.flatMap(result => result.attemptId ? [result.attemptId] : []);
      try {
        const charges = await loadCharges(attemptIds, controller.signal);
        if (controller.signal.aborted || generation !== comparisonGeneration.current) return;
        const priced = completed.map(result =>
          mergeAuthoritativeCharge(result, result.attemptId ? charges.get(result.attemptId) : undefined),
        );
        saved.results = priced;
        saved.turns = [...previousTurns, { ...currentTurn, results: priced }];
      } catch {
        if (controller.signal.aborted || generation !== comparisonGeneration.current) return;
        // BI1 (410): Preserve the visible answer immediately and mark charge pending so auto-tracking
        // updates ONLY the amount once settlement finishes, without duplicate inference.
        const pendingCharges = completed.map(result =>
          result.phase === 'complete' && result.attemptId && !hasPositiveSettledCharge(result)
            ? { ...result, customerChargeStatus: 'pending' }
            : result,
        );
        saved.results = pendingCharges;
        saved.turns = [...previousTurns, { ...currentTurn, results: pendingCharges }];
      }
    } catch (cause) {
      if (generation !== comparisonGeneration.current) return;
      if (controller.signal.aborted) {
        setResults(current => {
          const cancelled = current?.map(item => item.phase === 'connecting' || item.phase === 'streaming' ? { ...item, phase: 'cancelled' as const } : item) ?? null;
          if (cancelled) setHistory(items => items.map(item => item.id === comparisonId ? { ...item, results: cancelled } : item));
          return cancelled;
        });
      } else {
        setError(cause instanceof Error ? cause.message : 'Niu could not start this comparison.');
      }
    } finally {
      saved.results = saved.results.map(result => result.phase === 'connecting' || result.phase === 'streaming' ? { ...result, phase: 'cancelled' } : result);
      saved.turns = [...previousTurns, { ...currentTurn, results: saved.results }];
      try {
        if (persistenceStarted) {
          await saveComparison(saved);
          if (generation === comparisonGeneration.current && historyScope.current === submitIdentity) {
            activeComparisonIdRef.current = comparisonId;
            setActiveComparisonId(comparisonId);
            setResults(saved.results);
            setHistory(current => [saved, ...current.filter(item => item.id !== comparisonId)]);
            replaceWithCanonicalConversationUrl(saved.reference);
            if (!draftConsumed) {
              setPrompt(currentPrompt => (currentPrompt === submittedPrompt ? '' : currentPrompt));
              setAttachments([]);
              if (consumedDraftTicket) {
                void draft.consumeSentDraft(consumedDraftTicket);
              } else {
                draft.startFreshDraft();
              }
            }
          }
        }
      }
      catch (cause) { if (generation === comparisonGeneration.current) setError((cause as Error).message); }
      if (comparisonController.current === controller) comparisonController.current = null;
      if (generation === comparisonGeneration.current) {
        submittingComparisonRef.current = false;
        setRunning(false);
      }
    }
  }

  function cancelComparison() {
    comparisonController.current?.abort();
  }

  async function copyResponse(model: string, content: string) {
    try {
      if (!navigator.clipboard?.writeText) throw new Error('Clipboard access is unavailable.');
      await navigator.clipboard.writeText(content);
      setCopiedResponse(model);
      window.setTimeout(() => setCopiedResponse(current => current === model ? '' : current), 1800);
    } catch {
      setNotice('Clipboard access is unavailable. Select the response text to copy it.');
    }
  }

  const canSubmit = Boolean(hasUsableKey && organization && workspaceId && prompt.trim() && selectedModels.length >= minComparisonModels && selectedModels.length <= maxComparisonModels && temperature >= 0 && temperature <= 2 && validMaxTokens(maxTokens) && !running && !settingsSaving && !historyLoading && !modelsLoading && !modelsError && selectedModels.every(model => usableModels.includes(model)));
  const activeComparison = history.find(item => item.id === activeComparisonId);
  const keysLoading = workspaceKeysLoading || (!workspaceKeysReady && !keyLoadError) || availableKeys.loading;
  const selectedKeyLabel =
    managedKey?.name ??
    selectedKey?.name ??
    (usingWorkspaceSession
      ? workspace?.name || uiT('Workspace session', '当前工作空间')
      : keysLoading
        ? uiT('Loading keys…')
        : uiT('Choose API key'));
  const keyPickerError = availableKeys.error ? uiT(availableKeys.error) : keyLoadError ? uiT(keyLoadError) : selectedKey && usableModels.length < minComparisonModels ? uiT("This key does not allow any available models.") : '';
  const visiblePromptExamples = promptExamples.filter(item => promptCategory === 'all' || item.category === promptCategory);
  const currentWorkspaceSegment = workspace ? workspacePathSegment(workspace, workspaces) : workspaceId;
  const activeTurns = activeComparison?.turns ?? (results ? [{ prompt: activeComparison?.prompt ?? '', results }] : []);
  const pendingChargeAttemptKey = useMemo(() => {
    const ids = new Set<string>();
    for (const turn of activeTurns) {
      for (const result of turn.results) {
        if (result.phase === 'complete' && result.attemptId && isPendingCharge(result)) {
          ids.add(result.attemptId);
        }
      }
    }
    return [...ids].sort().join('\u0000');
  }, [activeTurns]);

  // BI1 (.146 / 410): When a turn's reply is already visible but payment settlement is still
  // resolving, track that exact same operation automatically and update ONLY its amount once
  // settled — never duplicating inference and never overwriting a positive charge with zero.
  useEffect(() => {
    if (!pendingChargeAttemptKey || running || !token || !workspaceId) return;
    const attemptIds = pendingChargeAttemptKey.split('\u0000').filter(Boolean);
    if (!attemptIds.length) return;
    let cancelled = false;
    let attempt = 0;
    let timer: number | null = null;
    let inFlight: AbortController | null = null;
    const targetIdentity = historyScope.current;

    const patchTurnCharges = (charges: Map<string, RequestLedgerEntry>) => {
      if (cancelled || historyScope.current !== targetIdentity || charges.size === 0) return;
      const patchList = (list: ComparisonResult[]) =>
        list.map(result =>
          result.attemptId && charges.has(result.attemptId)
            ? mergeAuthoritativeCharge(result, charges.get(result.attemptId))
            : result,
        );
      setResults(current => (current ? patchList(current) : current));
      setHistory(items =>
        items.map(item =>
          item.id === activeComparisonIdRef.current
            ? {
                ...item,
                results: patchList(item.results),
                turns: item.turns?.map(turn => ({ ...turn, results: patchList(turn.results) })),
              }
            : item,
        ),
      );
    };

    const pollOnce = async () => {
      if (cancelled) return;
      inFlight?.abort();
      const controller = new AbortController();
      inFlight = controller;
      try {
        const charges = await loadCharges(attemptIds, controller.signal);
        if (cancelled || controller.signal.aborted) return;
        patchTurnCharges(charges);
        const stillPending = attemptIds.some(id => {
          const entry = charges.get(id);
          return !entry || entry.customer_charge_status === 'pending';
        });
        if (!stillPending) return;
      } catch {
        if (cancelled || controller.signal.aborted) return;
      }
      attempt += 1;
      const delay = Math.min(5000, 1500 + attempt * 1000);
      timer = window.setTimeout(() => void pollOnce(), delay);
    };

    timer = window.setTimeout(() => void pollOnce(), 1500);
    const onResume = () => {
      if (timer !== null) {
        window.clearTimeout(timer);
        timer = null;
      }
      void pollOnce();
    };
    window.addEventListener('online', onResume);
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
      inFlight?.abort();
      window.removeEventListener('online', onResume);
    };
  }, [pendingChargeAttemptKey, running, token, workspaceId]);

  useEffect(() => () => {
    chargeReceiptController.current?.abort();
    chargeReceiptController.current = null;
  }, [historyIdentity]);

  function openChargeReceipt(result: ComparisonResult, trigger: HTMLButtonElement | null) {
    chargeReceiptOpener.current = trigger;
    savedReceiptScrollTopRef.current = transcriptRef.current?.scrollTop ?? null;
    chargeReceiptController.current?.abort();
    const initialBreakdown = result.customerChargeBreakdown ?? null;
    setChargeReceipt({
      result,
      breakdown: initialBreakdown,
      loading: Boolean(result.attemptId && !initialBreakdown),
      error: '',
    });
    if (!result.attemptId || !token || !workspaceId) return;
    const controller = new AbortController();
    chargeReceiptController.current = controller;
    const attemptId = result.attemptId;
    void fetch(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/requests/${encodeURIComponent(attemptId)}`,
      { headers: { authorization: `Bearer ${token}` }, signal: controller.signal },
    )
      .then(response => responseData<RequestLedgerEntry>(response))
      .then(entry => {
        if (controller.signal.aborted) return;
        const merged = mergeAuthoritativeCharge(result, entry);
        setChargeReceipt(current =>
          current && current.result.attemptId === attemptId
            ? {
                result: merged,
                breakdown: entry.customer_charge_breakdown ?? merged.customerChargeBreakdown ?? null,
                loading: false,
                error: '',
              }
            : current,
        );
      })
      .catch(() => {
        if (controller.signal.aborted) return;
        setChargeReceipt(current =>
          current && current.result.attemptId === attemptId
            ? {
                ...current,
                loading: false,
                error: current.breakdown
                  ? ''
                  : uiT('Could not load itemized charge details right now.', '暂时无法加载本次扣款明细。'),
              }
            : current,
        );
      });
  }

  const contextPanelData = buildChatContextPanelData(activeTurns, customerCharge, dashboard.models ?? [], workspaceRoot, { systemPrompt, maxTokens, temperature: temperatureEnabled ? temperature : null, logPayloads });
  const restoringPersistedConversation = Boolean(
    initialScope &&
      requestedSession &&
      !results &&
      !activeComparison &&
      historyErrorKind === 'transient',
  );
  const isFirstRunEmpty = Boolean(
    initialScope && !results && !activeComparison && !keyBlocked && !restoringPersistedConversation,
  );
  const lastTurn = activeTurns[activeTurns.length - 1];
  const lastTurnSignature = lastTurn
    ? lastTurn.results
        .map(
          r =>
            `${r.phase}:${r.content.length}:${r.reasoning?.length ?? 0}:${r.customerChargeStatus}:${r.customerChargeNanos ?? ''}`,
        )
        .join('|')
    : '';

  const isLatestReplyInView = useCallback((scroller: HTMLDivElement): boolean => {
    const distanceFromBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    return distanceFromBottom <= 40;
  }, []);

  const alignTranscriptToLatest = useCallback(
    (mode: 'auto' | 'smooth' = 'auto', preferStartIfLong = true) => {
      const scroller = transcriptRef.current;
      if (!scroller) return;
      const maxScroll = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
      const latestTurnEl =
        activeTurns.length > 0
          ? scroller.querySelector<HTMLElement>(`#generation-turn-${activeTurns.length}`)
          : null;
      let target = maxScroll;
      if (
        preferStartIfLong &&
        latestTurnEl &&
        scroller.clientHeight > 0 &&
        latestTurnEl.offsetHeight > Math.max(0, scroller.clientHeight - 24)
      ) {
        target = Math.max(0, Math.min(maxScroll, latestTurnEl.offsetTop - 16));
      }
      const prefersReducedMotion =
        typeof window !== 'undefined' &&
        Boolean(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches);
      const behavior: ScrollBehavior =
        mode === 'smooth' && !prefersReducedMotion ? 'smooth' : 'auto';
      lastProgrammaticScrollTopRef.current = target;
      if (behavior === 'auto') {
        scroller.scrollTop = target;
        lastProgrammaticScrollTopRef.current = scroller.scrollTop;
      } else if (typeof scroller.scrollTo === 'function') {
        scroller.scrollTo({ top: target, behavior: 'smooth' });
      } else {
        scroller.scrollTop = target;
        lastProgrammaticScrollTopRef.current = scroller.scrollTop;
      }
      lastObservedScrollTopRef.current = scroller.scrollTop;
      lastObservedMaxScrollRef.current = maxScroll;
      setShowJumpToLatest(false);
      requestAnimationFrame(() => {
        if (lastProgrammaticScrollTopRef.current === target || lastProgrammaticScrollTopRef.current === scroller.scrollTop) {
          lastProgrammaticScrollTopRef.current = null;
        }
      });
    },
    [activeTurns.length],
  );

  const noteUserScrollGesture = useCallback(() => {
    lastUserScrollGestureAtRef.current = Date.now();
  }, []);

  const handleTranscriptScroll = useCallback(() => {
    const scroller = transcriptRef.current;
    if (!scroller || isFirstRunEmpty || activeTurns.length === 0) return;
    const nextTop = scroller.scrollTop;
    const nextMax = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
    const prevTop = lastObservedScrollTopRef.current;
    const prevMax = lastObservedMaxScrollRef.current;
    lastObservedScrollTopRef.current = nextTop;
    lastObservedMaxScrollRef.current = nextMax;

    if (
      lastProgrammaticScrollTopRef.current !== null &&
      Math.abs(nextTop - lastProgrammaticScrollTopRef.current) <= 2
    ) {
      lastProgrammaticScrollTopRef.current = null;
      return;
    }
    lastProgrammaticScrollTopRef.current = null;
    const atEnd = isLatestReplyInView(scroller);
    if (atEnd) {
      followLatestRef.current = true;
      setShowJumpToLatest(false);
      return;
    }

    // BK1 (.149): Do NOT mistake layout/content/composer growth or browser scroll restoration
    // during loading for a user scrolling up. Only flip `followLatestRef` to false when the
    // reader genuinely scrolled upward (or performed an explicit scroll gesture during loading).
    const recentUserGesture = Date.now() - lastUserScrollGestureAtRef.current < 500;
    const isHydrating = historyLoading || !draft.ready || modelsLoading;
    const movedUpward = nextTop < prevTop - 2;
    const layoutGrewWithoutUpwardScroll = nextMax > prevMax && !movedUpward;

    if (
      followLatestRef.current &&
      (layoutGrewWithoutUpwardScroll || (isHydrating && !recentUserGesture) || (!movedUpward && !recentUserGesture))
    ) {
      alignTranscriptToLatest('auto', false);
      return;
    }

    followLatestRef.current = false;
    setShowJumpToLatest(true);
  }, [
    activeTurns.length,
    isFirstRunEmpty,
    isLatestReplyInView,
    historyLoading,
    draft.ready,
    modelsLoading,
    alignTranscriptToLatest,
  ]);

  const jumpToLatestReply = useCallback(() => {
    followLatestRef.current = true;
    pendingScrollToLatestRef.current = 'none';
    alignTranscriptToLatest('smooth', true);
  }, [alignTranscriptToLatest]);

  // BK1 (.149 / 420–421): Land on the latest reply on intentional send, direct open, or reload,
  // and keep following while at the end without stealing position from readers who scrolled up.
  useLayoutEffect(() => {
    const scroller = transcriptRef.current;
    if (!scroller || isFirstRunEmpty || activeTurns.length === 0) {
      setShowJumpToLatest(false);
      return;
    }
    const explicitHash = /^#generation-turn-(\d+)$/.exec(location.hash);
    if (explicitHash) {
      const requestedTurn = Number(explicitHash[1]);
      if (requestedTurn >= 1 && requestedTurn < activeTurns.length) {
        const targetEl = scroller.querySelector<HTMLElement>(`#generation-turn-${requestedTurn}`);
        if (targetEl) {
          followLatestRef.current = false;
          pendingScrollToLatestRef.current = 'none';
          const targetTop = Math.max(0, targetEl.offsetTop - 16);
          lastProgrammaticScrollTopRef.current = targetTop;
          scroller.scrollTop = targetTop;
          requestAnimationFrame(() => {
            lastProgrammaticScrollTopRef.current = null;
          });
          setShowJumpToLatest(!isLatestReplyInView(scroller));
          return;
        }
      }
    }
    if (pendingScrollToLatestRef.current !== 'none') {
      const mode = pendingScrollToLatestRef.current;
      pendingScrollToLatestRef.current = 'none';
      alignTranscriptToLatest(mode, true);
      const raf = requestAnimationFrame(() => {
        if (followLatestRef.current) alignTranscriptToLatest('auto', true);
      });
      return () => cancelAnimationFrame(raf);
    }
    if (followLatestRef.current) {
      alignTranscriptToLatest('auto', false);
    } else {
      setShowJumpToLatest(!isLatestReplyInView(scroller));
    }
  }, [
    activeComparisonId,
    activeTurns.length,
    lastTurnSignature,
    isFirstRunEmpty,
    historyLoading,
    draft.ready,
    draft.draftCount,
    modelsLoading,
    location.hash,
    alignTranscriptToLatest,
    isLatestReplyInView,
  ]);

  // BK1 (420): Respond to actual layout and visual viewport changes (composer resize, attachments,
  // wrapped lines, streaming, late settlement, IME / mobile keyboard) without timed focus tricks.
  useEffect(() => {
    if (isFirstRunEmpty || activeTurns.length === 0) return;
    const syncLayoutScroll = () => {
      const scroller = transcriptRef.current;
      if (!scroller) return;
      if (followLatestRef.current) {
        alignTranscriptToLatest('auto', false);
      } else {
        setShowJumpToLatest(!isLatestReplyInView(scroller));
      }
    };
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      observer = new ResizeObserver(syncLayoutScroll);
      if (transcriptRef.current) observer.observe(transcriptRef.current);
      if (transcriptContentRef.current) observer.observe(transcriptContentRef.current);
      if (composerDockRef.current) observer.observe(composerDockRef.current);
    }
    const vv = typeof window !== 'undefined' ? window.visualViewport : null;
    vv?.addEventListener('resize', syncLayoutScroll);
    return () => {
      observer?.disconnect();
      vv?.removeEventListener('resize', syncLayoutScroll);
    };
  }, [isFirstRunEmpty, activeTurns.length, alignTranscriptToLatest, isLatestReplyInView]);
  const explicitModelParam = useMemo(
    () => new URLSearchParams(location.search).get('model')?.trim() || '',
    [location.search],
  );
  const focusedModelEntryRef = useRef<string>('');
  useEffect(() => {
    if (!explicitModelParam || !isFirstRunEmpty || !draft.ready || !hasUsableKey || modelsLoading) {
      return;
    }
    const focusKey = `${location.key}:${explicitModelParam}`;
    if (focusedModelEntryRef.current === focusKey) return;
    focusedModelEntryRef.current = focusKey;
    const raf = requestAnimationFrame(() => {
      const textarea = composerRef.current?.querySelector<HTMLTextAreaElement>('textarea');
      if (textarea && !textarea.disabled) {
        textarea.focus();
      }
    });
    return () => cancelAnimationFrame(raf);
  }, [explicitModelParam, isFirstRunEmpty, draft.ready, hasUsableKey, modelsLoading, location.key]);
  const showComposer = Boolean(keyBlocked || (initialScope && modelAliases.length >= minComparisonModels));
  // BF1 (.142 / 392–399): Distinguish 1 eligible model (plain name, no chevron/picker/+),
  // >1 eligible models (atomic single-model switch via full readable name), and explicit
  // multi-model comparison (full model card + per-model rates + Exit comparison + visible count CTA).
  const hasAlternativeModels = usableModels.length > 1;
  const isComparing = selectedModels.length >= 2;
  const singleModelObj = selectedModels.length === 1
    ? (dashboard.models?.find(item => item.id === selectedModels[0]) ?? { id: selectedModels[0] })
    : null;
  const singleModelTitle = singleModelObj
    ? disambiguatedCatalogTitle(singleModelObj, dashboard.models ?? [])
    : '';
  const comparisonUniformUnit = useMemo(() => {
    if (!isComparing) return null;
    const priced = selectedModels
      .map(model => rateDetailsForModel(model))
      .filter(details => Boolean(details.fullLine));
    if (priced.length === 0) return null;
    const firstUnit = priced[0].unitLabel;
    if (!firstUnit) return null;
    return priced.every(details => details.unitLabel === firstUnit) ? firstUnit : null;
  }, [isComparing, selectedModels, dashboard.models, billingMode, managedKey, usingWorkspaceSession]);

  const activeComparisonCard = isComparing ? (
    <div className="w-full max-w-[980px] mx-auto space-y-2.5 text-left">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-0.5">
          <p className="text-base font-medium text-foreground">
            {selectedModels.length === 2
              ? uiT('Comparing 2 models', '对比两个模型')
              : uiF('Comparing {0} models', [selectedModels.length])}
          </p>
          <p className="text-xs text-muted-foreground">
            {comparisonUniformUnit
              ? `${comparisonUniformUnit} · ${uiT('Billed separately', '分别计费')}`
              : uiT('Billed separately', '分别计费')}
          </p>
        </div>
        <div className="flex items-center gap-2 shrink-0">
          {usableModels.length > 2 && (
            <Button
              ref={modelPickerFallback}
              type="button"
              variant="ghost"
              size="sm"
              disabled={!draft.ready || running || settingsSaving}
              onClick={event => openModelPicker(event, 'compare')}
            >
              {uiT('Edit', '修改')}
            </Button>
          )}
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!draft.ready || running || settingsSaving}
            onClick={exitComparison}
          >
            {uiT('Exit comparison', '结束对比')}
          </Button>
        </div>
      </div>
      <ul
        aria-label={uiT('Comparison models')}
        className="overflow-hidden rounded-xl border border-border bg-card divide-y divide-border"
      >
        {selectedModels.map(model => {
          const modelObj = dashboard.models?.find(item => item.id === model) ?? { id: model };
          const title = disambiguatedCatalogTitle(modelObj, dashboard.models ?? []);
          const details = rateDetailsForModel(model);
          const displayRate = comparisonUniformUnit ? details.rateLine : details.fullLine;
          return (
            <li key={model} className="flex items-center justify-between gap-3 px-4 py-3">
              <div className="min-w-0 space-y-0.5">
                <p className="text-sm font-medium text-foreground break-words">
                  {title}
                  {title !== model && <span className="sr-only"> {model}</span>}
                </p>
                {displayRate && (
                  <p className="text-xs text-muted-foreground tabular-nums">{displayRate}</p>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  ) : null;

  const singleModelHeaderBlock = selectedModels.length === 1 ? (
    <div className="space-y-0.5">
      {hasAlternativeModels ? (
        <Button
          ref={modelPickerFallback}
          type="button"
          variant="ghost"
          className="h-auto max-w-full justify-start gap-1.5 px-1.5 py-0.5 text-left text-base font-medium text-foreground whitespace-normal break-words"
          disabled={!draft.ready || running || settingsSaving}
          aria-label={uiF('Switch model ({0})', [singleModelTitle])}
          onClick={event => openModelPicker(event, 'switch')}
        >
          <span className="break-words">{singleModelTitle}</span>
          <ChevronDown size={15} className="shrink-0 text-muted-foreground" aria-hidden="true" />
        </Button>
      ) : (
        <p className="text-base font-medium text-foreground break-words">
          {singleModelTitle}
          {singleModelObj && singleModelTitle !== singleModelObj.id && (
            <span className="sr-only"> {singleModelObj.id}</span>
          )}
        </p>
      )}
      {singleTrialRate && (
        <p className="text-xs text-muted-foreground tabular-nums">{singleTrialRate}</p>
      )}
    </div>
  ) : selectedModels.length === 0 && !modelsLoading && !modelsError && usableModels.length > 0 ? (
    <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground" role="status">
      <span>
        {uiT(
          'The selected model is no longer available in this workspace. Choose an available model to continue.',
          '当前所选模型在此工作空间已不可用，请选择其他可用模型后继续。',
        )}
      </span>
      <Button
        ref={modelPickerFallback}
        type="button"
        variant="outline"
        size="sm"
        disabled={!draft.ready || running || settingsSaving}
        onClick={event => openModelPicker(event, 'switch')}
      >
        {uiT('Choose an available model', '选择可用模型')}
      </Button>
    </div>
  ) : null;

  const composerElement = showComposer ? <Popover open={chatSettingsOpen} onOpenChange={open => {if (open) {setSettingsSaveError('');setChatSettingsOpen(true);} else void closeChatSettings();}}>
          <GenerationComposer formRef={composerRef} onSubmit={compare} onDragOver={event => event.preventDefault()} onDrop={event => { event.preventDefault(); void addAttachments(event.dataTransfer.files); }} wrapSurface={surface => <PopoverAnchor asChild>{surface}</PopoverAnchor>}
            topBanner={
              !usingWorkspaceSession && noAvailableKeys && !managedKey
                ? <div className="composer-key-banner" role="status"><div className="composer-key-banner-copy"><KeyRound size={15} className="shrink-0 text-muted-foreground" aria-hidden="true" /><span>{uiT("No active API key in this workspace yet. Ask a workspace administrator to create one before trying models.", "当前工作空间暂无可用 API 密钥，请联系工作空间管理员创建后再试用模型。")}</span></div></div>
                : !usingWorkspaceSession && workspaceKeysReady && !availableKeys.loading && !noAvailableKeys && !managedKey && !selectedKey
                  ? <div className="composer-key-banner" role="status"><div className="composer-key-banner-copy"><KeyRound size={15} className="shrink-0 text-muted-foreground" aria-hidden="true" /><span>{uiT("Select an API key to send messages in this workspace.")}</span></div><Button type="button" size="sm" variant="outline" onClick={() => setApiSettingsOpen(true)}>{uiT("Choose API key")}</Button></div>
                  : null
            }
            prompt={{ id: 'playground-user-prompt', label: uiT("Prompt for all selected models"), placeholder: uiT("Message models…"), value: prompt, maxLength: 12000, required: true, disabled: !hasUsableKey || !draft.ready || running || settingsSaving, onChange: value => { setPrompt(value); draft.markEdited(); setNotice(''); setError(''); }, onKeyDown: event => { if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) { event.preventDefault(); if (canSubmit) event.currentTarget.form?.requestSubmit(); } } }}
            attachments={attachments.length > 0 ? <div className="flex flex-wrap gap-2 py-1">{attachments.map((file, index) => <div key={index} className="flex items-center gap-2 rounded-md border px-2 py-1 text-sm">{file.type === 'image' && <img src={file.content} alt="" className="size-8 rounded object-cover" />}<span>{file.name}</span><Button type="button" variant="ghost" size="icon" disabled={!draft.ready || running || settingsSaving} aria-label={uiF("Remove {0}", [file.name])} onClick={() => { setAttachments(current => current.filter((_, i) => i !== index)); draft.markEdited(); }}><X size={14}/></Button></div>)}</div> : null}
            leadingActions={<>
              <Input ref={attachmentInput} type="file" className="hidden" aria-label={uiT("Upload chat attachments")} multiple accept="image/png,image/jpeg,image/webp,text/*,.md,.json,.csv,.py,.ts,.js" onChange={event => void addAttachments(event.target.files)} />
              <Button type="button" variant="ghost" size="icon" className="shrink-0" disabled={!hasUsableKey || !draft.ready || running || settingsSaving} aria-label={uiT("Attach files")} onClick={() => attachmentInput.current?.click()}><Paperclip size={18}/></Button>
              {!isFirstRunEmpty && selectedModels.length === 1 && singleModelObj && (
                hasAlternativeModels ? (
                  <Button
                    ref={modelPickerFallback}
                    type="button"
                    variant="ghost"
                    className="h-9 min-w-0 shrink justify-start gap-1.5 px-2"
                    disabled={!draft.ready || running || settingsSaving}
                    aria-label={uiF('Switch model ({0})', [singleModelTitle])}
                    onClick={event => openModelPicker(event, 'switch')}
                  >
                    <ProviderLogo provider={modelIdentity(singleModelObj)} size="small" />
                    <span className="min-w-0 max-w-[14rem] truncate text-xs font-medium">{singleModelTitle}</span>
                    <ChevronDown size={14} className="shrink-0 text-muted-foreground" aria-hidden="true" />
                  </Button>
                ) : (
                  <span className="inline-flex h-9 min-w-0 items-center gap-1.5 px-2 text-xs font-medium text-foreground">
                    <ProviderLogo provider={modelIdentity(singleModelObj)} size="small" />
                    <span className="min-w-0 max-w-[14rem] truncate">{singleModelTitle}</span>
                  </span>
                )
              )}
              {!isFirstRunEmpty && selectedModels.length === 0 && usableModels.length > 0 && (
                <Button
                  ref={modelPickerFallback}
                  type="button"
                  variant="ghost"
                  className="h-9 min-w-0 shrink justify-start gap-1.5 px-2 text-xs font-medium text-muted-foreground"
                  disabled={!draft.ready || running || settingsSaving}
                  onClick={event => openModelPicker(event, 'switch')}
                >
                  {uiT('Choose an available model', '选择可用模型')}
                </Button>
              )}
            </>}
            trailingActions={<PopoverTrigger asChild><Button type="button" variant="ghost" size="icon" disabled={!draft.ready || running || settingsSaving} aria-label={uiT("Chat settings")} title={uiT("Chat settings")}><Settings2 size={18} /></Button></PopoverTrigger>}
            submitAction={running
              ? <Button type="button" size="icon" className="generation-composer-submit rounded-full" aria-label={uiT("Stop generating")} onClick={cancelComparison}><Square size={14} /></Button>
              : isComparing
                ? <Button type="submit" size="sm" className="generation-composer-submit generation-composer-submit-labeled rounded-full px-4 text-xs font-medium" disabled={!canSubmit || keyBlocked}>{selectedModels.length === 2 ? uiT('Send to 2 models', '发送给两个模型') : uiF('Send to {0} models', [selectedModels.length])}</Button>
                : <Button type="submit" size="icon" className="generation-composer-submit rounded-full" aria-label={uiF("Send to {0} {1}", [selectedModels.length, selectedModels.length === 1 ? uiT("model") : uiT("models")])} disabled={!canSubmit || keyBlocked}><ArrowUp size={19} /></Button>}
            blockedCover={keyBlocked ? <GenerationComposerCover icon={<KeyRound size={17} />}
              title={session?.permissions.write === false ? uiT("Ask a workspace administrator to replace this unavailable API key.", "此密钥已不可用，请联系工作空间管理员更换。") : uiT("This API key is invalid. Choose another or create a new one to continue.")}
              actions={session?.permissions.write !== false && <>{keyChoices.length > 0 && <Button type="button" variant="outline" onClick={() => setApiSettingsOpen(true)}>{uiT("Choose API key")}</Button>}<Button type="button" disabled={quickKey.busy} onClick={() => { quickKey.setError(''); setQuickKeyDialogOpen(true); }}>{uiT("Auto-create key", "自动创建试用密钥")}</Button></>} /> : null}
          />
          <p role="note" aria-label={uiT("Usage billing")} className="sr-only">{billingSummary}</p>
          {/* BC1 (.138 / 374–379) + BK1 (.149 / 420): Composer footer shares input side insets */}
          {draft.offlinePending ? (
            <div className="playground-composer-footer">
              <p role="status" className="text-xs text-muted-foreground">
                {uiT(
                  'Connection interrupted. Draft not saved yet — will save automatically when reconnected.',
                  '网络中断，草稿尚未保存。恢复连接后会自动保存。',
                )}
              </p>
            </div>
          ) : (draft.draftCount >= 2 ||
              (draft.draftCount >= 1 && (!draft.activeDraftId || !isFirstRunEmpty)) ||
              draft.saving ||
              (draft.saved &&
                hasMeaningfulChatDraft({
                  sessionId: activeComparisonId,
                  prompt,
                  models: selectedModels,
                  attachments,
                  settings: { systemPrompt, maxTokens, temperature, logPayloads },
                }))) ? (
            <div className="playground-composer-footer flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
              <div className="flex flex-wrap items-center gap-2">
                {(draft.draftCount >= 2 ||
                  (draft.draftCount >= 1 && (!draft.activeDraftId || !isFirstRunEmpty))) && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="h-7 px-2.5 text-xs"
                    disabled={running || settingsSaving}
                    onClick={event => {
                      draftsDialogOpener.current = event.currentTarget;
                      void draft.refreshDrafts();
                      setDraftsDialogOpen(true);
                    }}
                  >
                    {uiF('Drafts ({0})', [draft.draftCount])}
                  </Button>
                )}
                {draft.saving ? (
                  <span role="status">{uiT('Saving draft…', '正在保存草稿…')}</span>
                ) : draft.saved &&
                  draft.draftCount <= 1 &&
                  Boolean(draft.activeDraftId) &&
                  hasMeaningfulChatDraft({
                    sessionId: activeComparisonId,
                    prompt,
                    models: selectedModels,
                    attachments,
                    settings: { systemPrompt, maxTokens, temperature, logPayloads },
                  }) ? (
                  <span role="status">{uiT('Draft saved', '已保存草稿')}</span>
                ) : null}
              </div>
              {singleTrialRate && !explicitModelParam && (
                <Link
                  className="text-xs text-muted-foreground hover:underline"
                  to={`${workspaceRoot}/models/${selectedModels[0].split('/').map(encodeURIComponent).join('/')}`}
                >
                  {singleTrialRate}
                </Link>
              )}
            </div>
          ) : singleTrialRate && !explicitModelParam ? (
            <div className="playground-composer-footer">
              <Link
                className="block text-center text-xs text-muted-foreground hover:underline"
                to={`${workspaceRoot}/models/${selectedModels[0].split('/').map(encodeURIComponent).join('/')}`}
              >
                {singleTrialRate}
              </Link>
            </div>
          ) : null}

                <PopoverContent side="top" align="end" sideOffset={12} collisionPadding={12} aria-labelledby="chat-settings-title" className="w-[min(24rem,calc(100vw-2rem))] max-h-[var(--radix-popover-content-available-height)] overflow-y-auto space-y-4">
                  {settingsSaving && <p role="status" className="text-sm text-muted-foreground">{uiT("Saving settings…")}</p>}
                  {settingsSaveError && <div className="grid gap-2"><p role="alert" className="text-sm text-destructive">{uiT(settingsSaveError)}</p><Button type="button" variant="secondary" disabled={settingsSaving} onClick={() => void closeChatSettings()}>{uiT("Retry saving settings")}</Button></div>}
                  <div className="flex items-center justify-between gap-3"><h2 id="chat-settings-title" className="text-sm font-semibold">{uiT("Chat settings")}</h2><Button type="button" variant="ghost" size="icon" aria-label={uiT("Close chat settings")} disabled={settingsSaving} onClick={() => void closeChatSettings()}><X size={16} /></Button></div>
        <div className="flex items-start gap-3"><Checkbox id="chat-log-payloads" checked={logPayloads} disabled={!draft.ready || running || settingsSaving} onCheckedChange={value => { setLogPayloads(value === true); if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) draft.markEdited(); }} /><div className="space-y-1"><Label htmlFor="chat-log-payloads">{uiT("Save payloads in Logs")}</Label><p className="text-sm text-muted-foreground">{uiT("Keep request and response content in this workspace for 24 hours. Applies to new requests only.")}</p></div></div>
      <div className="grid grid-cols-1 gap-4">
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="playground-max-tokens">{uiT("Max output tokens")}</Label>
            {maxTokens !== null ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-auto shrink-0 whitespace-nowrap px-1.5 py-0 text-xs text-muted-foreground"
                aria-label={uiT("Use default max output tokens", "恢复默认最大输出 Token")}
                disabled={!draft.ready || running || settingsSaving}
                onClick={() => { setMaxTokens(null); if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) draft.markEdited(); }}
              >
                {uiT("Use default", "恢复默认")}
              </Button>
            ) : (
              <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">{uiT("Model default", "模型默认")}</span>
            )}
          </div>
          <Input
            id="playground-max-tokens"
            aria-describedby="playground-max-tokens-help"
            type="number"
            min="1"
            step="1"
            placeholder={uiT("Model default", "模型默认")}
            disabled={!draft.ready || running || settingsSaving}
            value={maxTokens === null || Number.isNaN(maxTokens) ? '' : maxTokens}
            aria-invalid={!validMaxTokens(maxTokens)}
            onChange={event => {
              const raw = event.target.value.trim();
              setMaxTokens(raw === '' ? null : Number(raw));
              if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) draft.markEdited();
            }}
          />
          <p id="playground-max-tokens-help" className="text-sm text-muted-foreground">{uiT("Leave blank to use the model’s own output limit (recommended for reasoning and code).", "留空将沿用模型自身输出上限（推理与代码生成推荐）。")}</p>
          {!validMaxTokens(maxTokens) && <p role="alert" className="text-sm text-destructive">{uiT("Enter a positive whole number.")}</p>}
        </div>
        <div className="space-y-2">
          <div className="flex items-center justify-between gap-2">
            <Label htmlFor="playground-temperature">{uiT("Temperature")}</Label>
            {temperatureEnabled ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="h-auto shrink-0 whitespace-nowrap px-1.5 py-0 text-xs text-muted-foreground"
                aria-label={uiT("Use default temperature", "恢复默认温度")}
                disabled={!draft.ready || running || settingsSaving}
                onClick={() => { setTemperature(defaultTemperature); setTemperatureEnabled(false); if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) draft.markEdited(); }}
              >
                {uiT("Use default", "恢复默认")}
              </Button>
            ) : (
              <span className="shrink-0 whitespace-nowrap text-xs text-muted-foreground">{uiT("Model default", "模型默认")}</span>
            )}
          </div>
          <Input
            id="playground-temperature"
            aria-describedby="playground-temperature-help"
            type="number"
            min="0"
            max="2"
            step="0.1"
            disabled={!draft.ready || running || settingsSaving}
            value={Number.isNaN(temperature) ? '' : temperature}
            aria-invalid={!Number.isFinite(temperature) || temperature < 0 || temperature > 2}
            onChange={event => {
              setTemperatureEnabled(true);
              setTemperature(event.target.value === '' ? NaN : Number(event.target.value));
              if (prompt.trim() || attachments.length > 0 || systemPrompt.trim()) draft.markEdited();
            }}
          />
          <p id="playground-temperature-help" className="text-sm text-muted-foreground">{uiT("Leave untouched to use the model default (recommended for reasoning models). Editing sends this value.", "保持默认将不发送 temperature（推理模型推荐）；修改后将随请求发送。")}</p>
          {(!Number.isFinite(temperature) || temperature < 0 || temperature > 2) && <p role="alert" className="text-sm text-destructive">{uiT("Enter a temperature from 0 to 2.")}</p>}
        </div>
        <div className="space-y-2"><Label htmlFor="playground-system-prompt">{uiT("System instructions")}</Label><Textarea id="playground-system-prompt" rows={3} maxLength={12000} disabled={!draft.ready || running || settingsSaving} value={systemPrompt} onChange={event => { setSystemPrompt(event.target.value); draft.markEdited(); }} placeholder={uiT("Optional")} /></div>

      </div>
                </PopoverContent>
        </Popover> : null;

  return <div className="playground-view">
    <div className="playground-chat-layout">
      <GenerationSessionBindings trigger={historyToggleRef} title={activeComparison ? sessionTitle(activeComparison) : (restoringPersistedConversation || Boolean(requestedSession)) ? uiT("Conversation", "会话") : explicitModelParam ? uiT("New chat", "新对话") : uiT("New generation")} hideToolbarTitle={Boolean((isFirstRunEmpty && explicitModelParam) || (!activeComparison && (restoringPersistedConversation || Boolean(requestedSession))))} contextPanel={contextPanelData} actions={usingWorkspaceSession && keyChoices.length === 0 ? undefined : <div className="playground-toolbar-actions">
            <GenerationKeyPicker
              triggerRef={apiKeyTriggerRef}
              open={apiSettingsOpen}
              onOpenChange={setApiSettingsOpen}
              ariaLabel={uiF("API key: {0}", [managedKey?.name ?? selectedKey?.name ?? uiT("Choose API key")])}
              triggerLabel={selectedKeyLabel}
              hasSelection={Boolean(managedKey || selectedKey || usingWorkspaceSession)}
              emphasizeMissing={!usingWorkspaceSession && !noAvailableKeys && !(workspaceKeysReady && !availableKeys.loading && !noAvailableKeys && !managedKey && !selectedKey)}
              loading={keysLoading}
              disabled={running || settingsSaving}
              selectedKeyId={selectedKeyId}
              keyOptions={availableKeys.keys.length ? availableKeys.keys : keyChoices.map(key => ({ ...key, workspace }))}
              currentWorkspaceId={workspaceId}
              errorText={keyPickerError}
              manageKeysHref={`${workspaceRoot}/keys`}
              onQuickCreateKey={noAvailableKeys && !keysLoading && session?.permissions.write !== false ? () => { quickKey.setError(''); setQuickKeyDialogOpen(true); } : undefined}
              quickCreating={quickKey.busy}
              onCreateKey={noAvailableKeys && !keysLoading && session?.permissions.write !== false ? () => void (async () => { if (!await draft.flush()) return; navigate(`${workspaceRoot}/keys`, { state: { createKey: true, returnTo: location.pathname + location.search + location.hash } }); })() : undefined}
              onSelectKey={value => {
                const chosen = availableKeys.keys.find(key => key.id === value);
                if (chosen && chosen.workspace.id !== workspaceId) { navigate(`/generations?new=1&workspace=${encodeURIComponent(workspacePathSegment(chosen.workspace, workspaces))}&key=${encodeURIComponent(chosen.slug || value)}`); return; }
                const selected = workspaceKeys.find(key => key.id === value);
                const next = new URLSearchParams(location.search); next.set('key', selected?.slug || value);
                navigate({ pathname: location.pathname, search: next.toString(), hash: location.hash }, { replace: true });
                setSelectedKeyId(value); setResults(null); setError('');
              }}
            />
          </div>} onNewSession={() => { if (draft.hasUnsavedChanges()) void draft.flush(); startNewComparison(); draft.startFreshDraft(); }} notice={historyError && <div className="grid justify-items-start gap-2 p-3"><p role="alert" className="text-sm text-destructive">{uiT(historyError)}</p><Button variant="ghost" onClick={()=>setHistoryRevision(value=>value+1)}>{uiT("Retry chat history")}</Button></div>} history={{context: (dashboard), currentKeys: (workspaceKeys), pending: ((historyLoading || !draft.ready) && history.length === 0), failed: (Boolean(historyError)), chats: (history), activeChat: (activeComparisonId ?? (requestedSession && !startWithNewChat ? requestedSession : null)), disabled: (running || settingsSaving || !draft.ready), onChat: (id=>{const item=history.find(item=>item.id===id);if(item){void (async()=>{if(draft.hasUnsavedChanges()) await draft.flush();const sessionDraft=draft.drafts.find(d=>d.session_id===item.id);if(sessionDraft){await draft.selectDraft(sessionDraft);}else{openComparison(item);draft.startFreshDraft();}const wsParam=new URLSearchParams(latestLocationRef.current.search).get('workspace');const wsQuery=wsParam&&workspaces.length>1?`?workspace=${encodeURIComponent(wsParam)}`:'';navigate(`/generations/${encodeURIComponent(item.reference??id)}${wsQuery}`);if(isMobile)setOpenMobile(false);})();}}), chatActions: (id=>{const item=history.find(item=>item.id===id);if(!item)return null;return (
              <DropdownMenu><DropdownMenuTrigger asChild><SidebarMenuAction ref={element => { if (element) historyActionButtons.current.set(item.id, element); else historyActionButtons.current.delete(item.id); }} showOnHover disabled={running || settingsSaving} aria-label={uiF("Actions for {0}", [sessionTitle(item)])}><MoreHorizontal /></SidebarMenuAction></DropdownMenuTrigger>
                <DropdownMenuContent side="right" align="start"><DropdownMenuItem onSelect={() => { historyDialogOpener.current = historyActionButtons.current.get(item.id) ?? null; setRenamingChat(item); setChatTitle(sessionTitle(item)); setRenameError(''); if (isMobile) setOpenMobile(false); }}><Pencil size={14} />{uiT("Rename")}</DropdownMenuItem><DropdownMenuItem disabled={exporting} onSelect={() => { void exportComparison(item); if (isMobile) setOpenMobile(false); }}><Download size={14} />{exporting ? uiT("Exporting…") : uiT("Export")}</DropdownMenuItem><DropdownMenuItem disabled={archiveBusy || running} onSelect={() => { void changeArchive(item, true); if (isMobile) setOpenMobile(false); }}><Archive size={14} />{uiT("Archive")}</DropdownMenuItem><DropdownMenuItem onSelect={() => { historyDialogOpener.current = historyActionButtons.current.get(item.id) ?? null; setDeletingChat(item); setDeleteError(''); if (isMobile) setOpenMobile(false); }}><Trash size={14} />{uiT("Delete")}</DropdownMenuItem></DropdownMenuContent>
              </DropdownMenu>);})}} onArchive={trigger => { historyDialogOpener.current = trigger; archiveFromMobileHistory.current = isMobile; setArchiveOpen(true); }} />

      <section className={`playground-chat-main${isFirstRunEmpty ? ' is-first-run' : ''}`} aria-label={uiT("Model comparison chat")}>
        <div
          ref={transcriptRef}
          onScroll={handleTranscriptScroll}
          onWheel={noteUserScrollGesture}
          onTouchMove={noteUserScrollGesture}
          onPointerDown={noteUserScrollGesture}
          onKeyDown={event => {
            if (['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(event.key)) {
              noteUserScrollGesture();
            }
          }}
          className="playground-transcript"
          aria-live="polite"
        >
          <div ref={transcriptContentRef} className={isFirstRunEmpty ? 'flex min-w-0 flex-1 flex-col justify-center gap-4' : 'flex min-w-0 flex-col gap-4'}>
          {error && !results && <p role="alert" className="playground-chat-error">{uiT(error)}</p>}
          {quickKey.error && !quickKeyDialogOpen && <p role="alert" className="playground-chat-error">{uiT(quickKey.error)}</p>}
          {selectedModels.some(model => unverifiedModels.includes(model)) && <Alert role="status"><AlertDescription>{uiT("Chat support is unverified for")}{" "}{selectedModels.filter(model => unverifiedModels.includes(model)).join(', ')}{uiT(". Confirm support with your platform administrator before sending.")}</AlertDescription></Alert>}
          {modelsError && <div role="alert" className="playground-chat-error">{uiT(modelsError)}{onRetryModels && <Button type="button" variant="ghost" disabled={modelsLoading} onClick={()=>void onRetryModels()}>{uiT("Retry model catalog")}</Button>}</div>}
          {!initialScope
            ? <Empty className="playground-chat-empty border-0 bg-transparent"><EmptyHeader><EmptyMedia variant="icon"><FlaskConical size={20} /></EmptyMedia><EmptyTitle><h2>{uiT("Add an API key")}</h2></EmptyTitle><EmptyDescription>{uiT("Use an API key to authorize generations and track usage.")}</EmptyDescription></EmptyHeader><EmptyContent><Button asChild variant="outline"><Link to="/workspaces">{uiT("Manage keys")}</Link></Button></EmptyContent></Empty>
            : restoringPersistedConversation
              ? <div role="status" className="mx-auto w-full max-w-[760px] space-y-3 py-8 text-left">
                  <h1 className="text-xl font-semibold tracking-tight text-foreground">{uiT("Restoring this conversation", "正在恢复这次会话")}</h1>
                  <p className="text-sm text-muted-foreground">{uiT("Connection interrupted. The saved reply will appear automatically once reconnected.", "连接中断，恢复后会自动显示原来的回答。")}</p>
                  <p className="text-sm text-muted-foreground">{uiT("No need to send again.", "无需重新发送。")}</p>
                </div>
            : isFirstRunEmpty
                ? <div className="playground-first-run">
                  {!explicitModelParam && videoKey && <div className="flex justify-center gap-2" aria-label={uiT("Generation mode", "生成模式")}>
                    <Button variant="secondary" size="sm" aria-pressed="true"><IconMessageChatbot size={16} />{uiT("Chat", "对话")}</Button>
                    <Button variant="ghost" size="sm" asChild><Link to={`/generations?new=video${currentWorkspaceSegment ? `&workspace=${encodeURIComponent(currentWorkspaceSegment)}` : ''}&key=${encodeURIComponent(videoKey)}`}><Video size={16} />{uiT("Video", "视频")}</Link></Button>
                  </div>}
                  {explicitModelParam ? (
                    <div className="playground-first-run-heading is-left-aligned w-full max-w-[980px] mx-auto text-left">
                      <h1 className="text-2xl font-semibold tracking-tight text-foreground">{uiT("New chat", "新对话")}</h1>
                      {isComparing ? activeComparisonCard : singleModelHeaderBlock}
                      {modelsLoading ? <ListRowsSkeleton rows={2} label={uiT("Loading model catalog…")} /> : !modelsError && modelAliases.length===0 ? <p>{uiT("No text models are available. Ask a platform administrator to add a model route to the catalog.")}</p> : null}
                    </div>
                  ) : (
                    <div className={`playground-first-run-heading w-full max-w-[980px] mx-auto ${isComparing ? 'is-left-aligned text-left' : ''}`}>
                      <h2>{uiT("What would you like to create?")}</h2>
                      {videoKey && <p>{uiT("Write, build, compare models or generate a video.")}</p>}
                      {isComparing ? (
                        <div className="pt-2">{activeComparisonCard}</div>
                      ) : (
                        singleModelHeaderBlock && <div className="flex flex-col items-center pt-1">{singleModelHeaderBlock}</div>
                      )}
                      {modelsLoading ? <ListRowsSkeleton rows={2} label={uiT("Loading model catalog…")} /> : !modelsError && modelAliases.length===0 ? <p>{uiT("No text models are available. Ask a platform administrator to add a model route to the catalog.")}</p> : null}
                    </div>
                  )}
                  {composerElement}
                  {!explicitModelParam && !prompt.trim() && hasUsableKey && !modelsLoading && !modelsError && usableModels.length > 0 && <fieldset className="playground-starter-picker min-w-0" aria-label={uiT("Example tasks")}>
                    <div className="flex flex-wrap items-center justify-center gap-2">
                      <Tabs value={promptCategory} onValueChange={value => setPromptCategory(value as typeof promptCategory)} className="playground-starter-tabs">
                        <TabsList aria-label={uiT("Task category")} className="playground-starter-categories">
                          {promptCategories.map(category => <TabsTrigger key={category.id} value={category.id} className="playground-starter-category">{uiT(category.label)}</TabsTrigger>)}
                        </TabsList>
                      </Tabs>
                    </div>
                    <div className="playground-starters" aria-label={uiT("Example prompts")}>
                      {visiblePromptExamples.map(item => <Button key={item.id} type="button" variant="ghost" className="playground-starter" disabled={!hasUsableKey || running || settingsSaving || !draft.ready || Boolean(modelsError) || (modelsLoading || modelAliases.length === 0)} onClick={() => {setPrompt(item.text); draft.markEdited(); setError(''); setNotice(''); requestAnimationFrame(() => composerRef.current?.querySelector<HTMLTextAreaElement>('textarea')?.focus()); }}><strong>{uiT(item.title)}</strong><span>{uiT(item.summary)}</span><ArrowRight size={16} aria-hidden="true" /></Button>)}
                    </div>
                  </fieldset>}
                </div>
                : !results
                ? null
                : <>{(activeComparison?.turns ?? [{ prompt: activeComparison?.prompt ?? '', results, attachments: activeComparison?.attachments }]).map((turn, turnIndex) => <div className="playground-comparison-thread" id={`generation-turn-${turnIndex + 1}`} tabIndex={-1} key={turnIndex}>
                  <div className="playground-user-prompt min-w-0"><span>{uiT("You")}</span>
                    <ChatTurnAttachments key={activeComparisonId ?? 'new'} attachments={turn.attachments ?? []} />
                    <p>{turn.prompt}</p>
                  </div>
                  {error && <p role="alert" className="playground-chat-error">{uiT(error)}</p>}
                  <section className="playground-results" aria-labelledby={`playground-results-title-${turnIndex}`}>
                    <div className={turn.results.length === 1 ? "sr-only" : "playground-results-heading"}><h2 id={`playground-results-title-${turnIndex}`}>{uiT("Responses")}</h2><span>{turn.results.length} {turn.results.length === 1 ? uiT("model") : uiT("models")}</span></div>
                    <div className="playground-result-grid" data-model-count={turn.results.length}>{turn.results.map((result, index) => {
                      const modelTitle = disambiguatedCatalogTitle(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model }, dashboard.models ?? []);
                      const webArtifact = result.phase === 'complete' && result.content
                        ? extractPreviewableWebArtifact(result.content, turn.prompt.split('\n')[0]?.trim().slice(0, 60))
                        : null;
                      const responseMarkdown = <div className="playground-response"><ReactMarkdown remarkPlugins={[remarkGfm, remarkMath]} rehypePlugins={[[rehypeKatex, { trust: false, strict: false }]]}>{mathDelimiters(result.content)}</ReactMarkdown></div>;
                      return <article className="panel playground-result-card" key={result.model + '-' + index}>
                      <div className="playground-result-card-heading"><div><ProviderLogo provider={modelIdentity(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model })} size="small" /><h3>{modelTitle}{modelTitle !== result.model && <span className="sr-only"> {result.model}</span>}</h3></div><Button type="button" variant="ghost" className="playground-status-trigger h-auto p-0" title={result.phase === 'connecting' || result.phase === 'streaming' ? uiT("View progress") : uiT("Generation details")} onClick={() => openGenerationsContextRun(`turn-${turnIndex + 1}:${result.model}:${index}`)}><Badge variant={result.phase === 'failed' ? 'destructive' : 'secondary'}>{result.phase === 'failed' ? uiT("Failed") : result.phase === 'cancelled' ? uiT("Cancelled") : result.phase === 'connecting' ? uiT("Connecting") : result.phase === 'streaming' ? uiT("Generating") : uiT(generationOutcome(result.finishReason).label)}</Badge></Button></div>
                      {result.phase === 'complete' && generationOutcome(result.finishReason).detail && <p className="px-5 pt-3 text-sm text-muted-foreground">{uiT(generationOutcome(result.finishReason).detail)}</p>}
                      {result.phase === 'failed' && <p className="playground-response-error">{result.httpStatus && <span>HTTP {result.httpStatus} · </span>}{result.error && uiT(result.error)}</p>}
                      {result.reasoning && <ReasoningPanel reasoning={result.reasoning} thinking={(result.phase === 'connecting' || result.phase === 'streaming') && !result.content} />}
                      {result.content ? (webArtifact ? <PlaygroundArtifactResponse artifact={webArtifact} modelLabel={modelTitle}>{responseMarkdown}</PlaygroundArtifactResponse> : responseMarkdown) : result.phase === 'cancelled' ? <p className="playground-response-error">{uiT("Cancelled before any output arrived.")}</p> : result.phase === 'failed' ? null : result.phase === 'complete' ? (result.reasoning ? null : <p className="playground-response text-muted-foreground">{uiT("No text output was returned.")}</p>) : result.reasoning ? null : <div className="playground-response playground-response-pending">{result.phase === 'streaming' ? uiT("Waiting for more output…") : uiT("Waiting for a response…")}</div>}
                      <div className="playground-result-footer">
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                          {result.customerChargeStatus === 'charged' && result.customerChargeNanos != null && result.customerChargeCurrency ? (
                            <>
                              <span className="text-muted-foreground tabular-nums">
                                {uiF('Charged {0}', [money(result.customerChargeNanos, result.customerChargeCurrency)])}
                              </span>
                              {(result.attemptId || result.customerChargeBreakdown) && (
                                <Button
                                  type="button"
                                  variant="ghost"
                                  size="sm"
                                  className="h-auto px-1.5 py-0.5 text-sm font-medium text-foreground"
                                  onClick={event => openChargeReceipt(result, event.currentTarget)}
                                >
                                  {uiT('View details', '查看明细')}
                                </Button>
                              )}
                            </>
                          ) : isPendingCharge(result) ? (
                            <span role="status" className="text-muted-foreground">
                              {uiT('Checking charge…', '正在核对费用')}
                            </span>
                          ) : (
                            <span className="text-muted-foreground">{customerCharge(result)}</span>
                          )}
                        </div>
                        <div className="playground-result-actions">
                          <Button type="button" variant="ghost" size="sm" onClick={() => openGenerationsContextRun(`turn-${turnIndex + 1}:${result.model}:${index}`)}>{result.phase === 'connecting' || result.phase === 'streaming' ? uiT("View progress") : uiT("Generation details")}</Button>
                          {result.content && <Button type="button" variant="ghost" size="sm" aria-label={uiF("Copy {0} response", [result.model])} onClick={() => void copyResponse(`${turnIndex}:${result.model}`, result.content)}><ClipboardCopy size={14} />{copiedResponse === `${turnIndex}:${result.model}` ? uiT("Copied") : uiT("Copy")}</Button>}
                          {result.attemptId && <Link className="playground-attempt-link" to={workspaceRoot + '/executions?modelAlias=' + encodeURIComponent(result.model) + '#gateway-attempt-' + encodeURIComponent(result.attemptReference??result.attemptId)}>{uiT("Inspect request")}</Link>}
                        </div>
                      </div>
                    </article>;
                    })}</div>
                    {turn.results.length > 1 && <details className="playground-measurement-details">
                      <summary><Timer size={16} />{uiT("Compare measured usage")}</summary>
                      <div className="playground-measurements">
                        <div className="playground-metric-table-wrap"><ShadcnTable className="playground-metric-table" style={{ minWidth: (516 + (turn.results.length - 2) * 224) + 'px' }}><caption className="playground-table-caption">{uiT("Each value comes from these requests. Missing gateway evidence remains unknown.")}</caption><TableHeader><TableRow>
                          <TableHead scope="col">{uiT("Measure")}</TableHead>
                          {turn.results.map((result, index) => <Fragment key={result.model}>
                            <TableHead scope="col" className={index === 0 ? 'playground-baseline-column' : undefined}>{index === 0 ? <>{uiT("Baseline")}<br /><span>{disambiguatedCatalogTitle(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model }, dashboard.models ?? [])}{disambiguatedCatalogTitle(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model }, dashboard.models ?? []) !== result.model && <span className="sr-only"> {result.model}</span>}</span></> : <>{disambiguatedCatalogTitle(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model }, dashboard.models ?? [])}{disambiguatedCatalogTitle(dashboard.models?.find(item => item.id === result.model) ?? { id: result.model }, dashboard.models ?? []) !== result.model && <span className="sr-only"> {result.model}</span>}</>}</TableHead>
                            {index > 0 && <TableHead scope="col" className="playground-delta-heading" aria-label={uiF("Difference for {0} versus baseline", [result.model])}>{uiT("Δ vs baseline")}</TableHead>}
                          </Fragment>)}
                        </TableRow></TableHeader><TableBody>{comparisonMetrics.map(metric => <TableRow key={metric.key}>
                          <TableHead scope="row">{uiT(metric.label)}</TableHead>
                          {turn.results.map((result, index) => <Fragment key={result.model}>
                            <TableCell className={index === 0 ? 'playground-baseline-column' : undefined}>{metricValue(result, metric.key)}</TableCell>
                            {index > 0 && <TableCell className="playground-delta-cell">{turn.results[0] ? metricDifference(turn.results[0], result, metric.key) : uiT("Not comparable")}</TableCell>}
                          </Fragment>)}
                        </TableRow>)}</TableBody></ShadcnTable></div>
                      </div>
                    </details>}
                  </section>
                </div>)}</>}
          {notice && <p className="playground-result-notice" role="status">{uiT(notice)}</p>}
          {draftNavigation.pending && <p className="playground-result-notice" role="status">{uiT("Saving draft before leaving…")}</p>}
          {draft.loadFailed && draft.error && <div role="alert" className="playground-chat-error">{uiT(draft.error)}<Button type="button" variant="ghost" onClick={draft.retry}>{uiT("Retry loading draft")}</Button></div>}
          </div>
        </div>

        <Dialog open={draftNavigation.failed} onOpenChange={open => {if (!open) draftNavigation.stay();}}>
          <DialogContent>
            <DialogHeader><DialogTitle>{uiT("Draft not saved")}</DialogTitle><DialogDescription>{uiT("Your latest changes are still here. Stay to review and save them, or leave without saving these changes.")}</DialogDescription></DialogHeader>
            <DialogFooter>
              <Button variant="ghost" onClick={draftNavigation.leave}>{uiT("Leave without saving")}</Button>
              <Button variant="outline" onClick={draftNavigation.stay}>{uiT("Stay here")}</Button>
              {!draft.conflict && <Button onClick={()=>{draft.retry();draftNavigation.retry();}}>{uiT("Retry saving")}</Button>}
            </DialogFooter>
          </DialogContent>
        </Dialog>

        {!isFirstRunEmpty && !restoringPersistedConversation && (
          <div ref={composerDockRef} className="playground-composer-dock space-y-2">
            {showJumpToLatest && (
              <div className="playground-jump-to-latest">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="rounded-full bg-popover shadow-xs"
                  onClick={jumpToLatestReply}
                >
                  {uiT('View latest reply', '查看最新回答')}
                </Button>
              </div>
            )}
            {activeComparisonCard && <div className="px-4 sm:px-6">{activeComparisonCard}</div>}
            {composerElement}
          </div>
        )}
      </section>
    </div>

    <Dialog open={archiveOpen} onOpenChange={open => { setArchiveOpen(open); if (!open && new URLSearchParams(location.search).has('archived')) { const params = new URLSearchParams(location.search); params.delete('archived'); const q = params.toString(); navigate(`${location.pathname}${q ? `?${q}` : ''}${location.hash}`, { replace: true }); } }}>
      <DialogContent className="max-h-[85dvh] overflow-y-auto sm:max-w-lg" onCloseAutoFocus={event => {
        if (archiveFromMobileHistory.current && isMobile) {
          event.preventDefault();
          archiveFromMobileHistory.current = false;
          setOpenMobile(true);
        } else restoreHistoryFocus(event);
      }}><DialogHeader><DialogTitle>{uiT("Archived sessions")}</DialogTitle><DialogDescription>{uiT("Restore a Chat or Video session to Generations history.")}</DialogDescription></DialogHeader>
        {archivedChats.length > 0 && <h3 className="text-sm font-medium">{uiT("Chats")}</h3>}
        {archiveError && <div className="grid justify-items-start gap-2"><p role="alert" className="text-sm text-destructive">{uiT(archiveError)}</p>{archiveReadFailed && <Button variant="secondary" disabled={archiveLoading} onClick={() => setArchiveRevision(value => value + 1)}>{uiT("Retry")}</Button>}</div>}
        {archiveLoading ? <TableSkeleton columns={2} rows={3} label={uiT("Loading archived chats…")} /> : archivedChats.length === 0 ? null : <div className="max-h-[60vh] overflow-auto"><ShadcnTable className="table-fixed"><TableHeader><TableRow><TableHead>{uiT("Chat")}</TableHead><TableHead className="w-32 text-right">{uiT("Action")}</TableHead></TableRow></TableHeader><TableBody>{archivedChats.map(item => <TableRow key={item.id}><TableCell className="whitespace-normal break-words">{sessionTitle(item)}</TableCell><TableCell className="text-right"><Button variant="ghost" disabled={archiveBusy || running} onClick={() => void changeArchive(item, false)} aria-label={uiF("Restore {0}", [sessionTitle(item)])}>{uiT("Restore")}</Button></TableCell></TableRow>)}</TableBody></ShadcnTable></div>}
        <VideoArchivedSessions chatsEmpty={!archiveLoading && !archiveError && archivedChats.length === 0} context={dashboard} open={archiveOpen} disabled={running||archiveBusy}/>
      </DialogContent>
    </Dialog>

    <Dialog open={Boolean(deletingChat)} onOpenChange={open => { if (!open && !deleting) setDeletingChat(null); }}>
      <DialogContent className="sm:max-w-sm" onCloseAutoFocus={restoreHistoryFocus}><DialogHeader><DialogTitle>{uiT("Delete chat?")}</DialogTitle><DialogDescription>{uiT("This removes the saved conversation. Request logs and billing records are kept.")}</DialogDescription></DialogHeader>
        {deleteError && <p role="alert">{uiT(deleteError)}</p>}
        <div className="flex justify-end gap-2"><Button variant="ghost" disabled={deleting} onClick={() => setDeletingChat(null)}>{uiT("Cancel")}</Button><Button variant="destructive" disabled={deleting} onClick={async () => {
          if (!deletingChat || deleting) return;
          const item = deletingChat, endpoint = historyEndpoint, identity = historyIdentity;
          setDeleting(true); setDeleteError('');
          try {
            const response = await fetch(`${endpoint}/${item.id}`, { method: 'DELETE', headers: { authorization: `Bearer ${token}` } });
            if (!response.ok) throw new Error('delete failed');
            invalidateForMutation(token,endpoint,'DELETE');
            if (historyScope.current !== identity) return;
            setHistory(items => items.filter(saved => saved.id !== item.id));
            if (activeComparisonId === item.id) {
              startNewComparison();
              if (location.pathname.startsWith('/generations/') || (requestedSession && (requestedSession === item.id || requestedSession === item.reference))) {
                const params = new URLSearchParams(location.search);
                params.delete('session');
                const query = params.toString();
                const basePath = location.pathname.startsWith('/generations/') ? '/generations' : location.pathname;
                navigate(`${basePath}${query ? `?${query}` : ''}${location.hash}`, { replace: true });
              }
            }
            setDeletingChat(null);
          } catch { if (historyScope.current === identity) setDeleteError('Could not delete this chat. Try again.'); }
          finally { setDeleting(false); }
        }}>{deleting ? uiT("Deleting…") : uiT("Delete chat")}</Button></div>
      </DialogContent>
    </Dialog>

    <Dialog open={Boolean(renamingChat)} onOpenChange={open => { if (!open && !renaming) setRenamingChat(null); }}>
      <DialogContent className="sm:max-w-sm" onCloseAutoFocus={restoreHistoryFocus}><DialogHeader><DialogTitle>{uiT("Rename chat")}</DialogTitle><DialogDescription className="sr-only">{uiT("Set a title for this conversation.")}</DialogDescription></DialogHeader>
        <form className="grid gap-4" onSubmit={async event => {
          event.preventDefault(); if (!renamingChat || !chatTitle.trim() || renaming) return;
          setRenaming(true); setRenameError('');
          const updated = { ...renamingChat, title: chatTitle.trim() };
          try { await saveComparison(updated); setHistory(items => items.map(item => item.id === updated.id ? updated : item)); setRenamingChat(null); }
          catch { setRenameError('Could not rename this chat. Try again.'); }
          finally { setRenaming(false); }
        }}>
          <Input aria-label={uiT("Chat title")} value={chatTitle} onChange={event => setChatTitle(event.target.value)} maxLength={120} autoFocus />
          {renameError && <p role="alert">{uiT(renameError)}</p>}
          <div className="flex justify-end gap-2"><Button type="button" variant="ghost" disabled={renaming} onClick={() => setRenamingChat(null)}>{uiT("Cancel")}</Button><Button type="submit" disabled={renaming || !chatTitle.trim()}>{renaming ? uiT("Saving…") : uiT("Save")}</Button></div>
        </form>
      </DialogContent>
    </Dialog>

    <QuickKeyDialog
      open={quickKeyDialogOpen}
      onOpenChange={setQuickKeyDialogOpen}
      mode="create"
      canWrite={session?.permissions.write !== false}
      workspaceRoot={workspaceRoot}
      returnTo={`${location.pathname}${location.search}${location.hash}`}
      busy={quickKey.busy}
      error={quickKey.error}
      onQuickCreate={() => void handleQuickCreateKey()}
      onCustomCreate={() => void (async () => {
        if (!await draft.flush()) return;
        setQuickKeyDialogOpen(false);
        navigate(`${workspaceRoot}/keys`, { state: { createKey: true, returnTo: `${location.pathname}${location.search}${location.hash}` } });
      })()}
    />
    <Dialog
      open={draftsDialogOpen}
      onOpenChange={open => {
        setDraftsDialogOpen(open);
      }}
    >
      <DialogContent
        className="sm:max-w-md"
        onCloseAutoFocus={event => {
          event.preventDefault();
          const textarea = composerRef.current?.querySelector<HTMLTextAreaElement>('textarea');
          if (textarea && !textarea.disabled) {
            textarea.focus();
          } else if (draftsDialogOpener.current?.isConnected) {
            draftsDialogOpener.current.focus();
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Unsent drafts', '未发送的草稿')}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiT('Choose an unsent draft to continue editing without sending.', '选择一份未发送草稿继续编辑，不会自动发送。')}
          </DialogDescription>
        </DialogHeader>
        {draft.drafts.length === 0 ? (
          <p className="py-4 text-sm text-muted-foreground">
            {uiT('No unsent drafts saved.', '当前没有未发送的草稿。')}
          </p>
        ) : (
          <ul className="max-h-[55dvh] space-y-2 overflow-y-auto" aria-label={uiT('Unsent drafts', '未发送的草稿')}>
            {draft.drafts.map(item => {
              const preview = draftPreviewLine(item);
              const locale = readUILocale();
              const joiner = locale === 'zh-CN' ? '、' : ', ';
              const readableModels = item.payload.models.map(m =>
                disambiguatedCatalogTitle(
                  dashboard.models?.find(entry => entry.id === m) ?? { id: m },
                  dashboard.models ?? [],
                ),
              );
              const isMultiDraft = item.payload.models.length >= 2;
              const attachmentCount = item.payload.attachments.length;
              const attachmentSummary =
                attachmentCount === 1
                  ? uiT('1 attachment', '1 个附件')
                  : attachmentCount > 1
                    ? uiF('{0} attachments', [attachmentCount])
                    : '';
              const timeLabel = formatDraftClockTime(item.updated_at, locale);
              const summaryLine = isMultiDraft
                ? [
                    item.payload.models.length === 2
                      ? uiT('Comparing 2 models', '对比两个模型')
                      : uiF('Comparing {0} models', [item.payload.models.length]),
                    attachmentSummary,
                    timeLabel,
                  ]
                    .filter(Boolean)
                    .join(' · ')
                : [readableModels[0] ?? '', timeLabel].filter(Boolean).join(' · ');
              const detailLine = isMultiDraft
                ? readableModels.join(joiner)
                : attachmentCount === 1
                  ? item.payload.attachments[0].name
                  : attachmentSummary;
              const isCurrent = draft.activeDraftId === item.id;
              return (
                <li key={item.id} className="flex items-start gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    className={`h-auto min-w-0 flex-1 flex-col items-start gap-1 px-3.5 py-2.5 text-left font-normal whitespace-normal ${isCurrent ? 'border-foreground/40 bg-muted/30' : ''}`}
                    onClick={() =>
                      void (async () => {
                        await draft.selectDraft(item);
                        setDraftsDialogOpen(false);
                      })()
                    }
                  >
                    <span className="line-clamp-2 w-full text-sm font-medium text-foreground break-words">
                      {preview || uiT('Untitled draft', '未命名草稿')}
                    </span>
                    {summaryLine && (
                      <span className="w-full text-xs text-muted-foreground tabular-nums break-words">
                        {summaryLine}
                      </span>
                    )}
                    {detailLine && (
                      <span className="w-full text-xs text-muted-foreground break-words">
                        {detailLine}
                      </span>
                    )}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="mt-1 shrink-0 text-muted-foreground hover:text-destructive"
                    aria-label={uiT('Discard draft', '删除草稿')}
                    onClick={() =>
                      void (async () => {
                        const wasActive = draft.activeDraftId === item.id;
                        const ok = await draft.discardDraft(item.id);
                        if (ok && wasActive) {
                          setPrompt('');
                          setAttachments([]);
                          setSystemPrompt('');
                        }
                      })()
                    }
                  >
                    <Trash size={15} aria-hidden="true" />
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            onClick={() => setDraftsDialogOpen(false)}
          >
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <Dialog
      open={Boolean(chargeReceipt)}
      onOpenChange={open => {
        if (!open) {
          chargeReceiptController.current?.abort();
          chargeReceiptController.current = null;
          setChargeReceipt(null);
        }
      }}
    >
      <DialogContent
        className="sm:max-w-md"
        onCloseAutoFocus={event => {
          event.preventDefault();
          const opener = chargeReceiptOpener.current;
          if (opener?.isConnected) {
            opener.focus({ preventScroll: true });
          }
          const savedScroll = savedReceiptScrollTopRef.current;
          if (transcriptRef.current && savedScroll !== null) {
            transcriptRef.current.scrollTop = savedScroll;
          }
          savedReceiptScrollTopRef.current = null;
        }}
      >
        <DialogHeader>
          <DialogTitle>{uiT('Charge details', '本次扣款')}</DialogTitle>
          <DialogDescription className="sr-only">
            {uiT(
              'Settled customer charge breakdown for this turn.',
              '本次回答的实际结算扣款明细。',
            )}
          </DialogDescription>
        </DialogHeader>
        {chargeReceipt && (() => {
          const locale = readUILocale();
          const currency =
            chargeReceipt.breakdown?.currency ??
            chargeReceipt.result.customerChargeCurrency ??
            'USD';
          const settledTotalNanos =
            chargeReceipt.breakdown?.total_nanos ??
            chargeReceipt.result.customerChargeNanos;
          const formatTokenInt = (raw?: string | number | null) => {
            if (raw == null) return null;
            const n = typeof raw === 'number' ? raw : Number(raw);
            return Number.isFinite(n) ? n.toLocaleString(locale) : String(raw);
          };
          const lineLabel = (line: CustomerChargeLine): string => {
            const count = formatTokenInt(line.tokens);
            switch (line.kind) {
              case 'input':
                return count != null ? uiF('Input {0} tokens', [count]) : uiT('Input', '输入');
              case 'cached_input':
                return count != null
                  ? uiF('Cached input {0} tokens', [count])
                  : uiT('Cached input', '缓存输入');
              case 'cache_write_input':
                return count != null
                  ? uiF('Cache write {0} tokens', [count])
                  : uiT('Cache write', '缓存写入');
              case 'output':
                return count != null ? uiF('Output {0} tokens', [count]) : uiT('Output', '输出');
              case 'reasoning_output':
                return count != null
                  ? uiF('Reasoning output {0} tokens', [count])
                  : uiT('Reasoning output', '推理输出');
              case 'request_fee':
                return uiT('Request fee', '单次请求费');
              case 'minimum_adjustment':
                return uiT('Minimum charge adjustment', '最低消费补差');
              case 'adjustment':
                return uiT('Billing adjustment', '账务调整');
              default:
                return line.kind;
            }
          };
          return (
            <div className="space-y-3 text-sm">
              {chargeReceipt.loading ? (
                <p role="status" className="py-2 text-muted-foreground">
                  {uiT('Loading charge details…', '正在加载扣款明细…')}
                </p>
              ) : chargeReceipt.breakdown && chargeReceipt.breakdown.lines.length > 0 ? (
                <div className="divide-y divide-border">
                  {chargeReceipt.breakdown.lines.map((line, idx) => (
                    <div key={`${line.kind}-${idx}`} className="py-2.5">
                      <div className="flex items-baseline justify-between gap-4">
                        <span className="text-foreground">{lineLabel(line)}</span>
                        <span className="shrink-0 font-medium tabular-nums text-foreground">
                          {money(line.amount_nanos, currency)}
                        </span>
                      </div>
                      {line.cached_tokens_included_at_same_rate && (
                        <p className="mt-1 text-xs text-muted-foreground">
                          {uiF('{0} cached input tokens included at the same rate.', [
                            formatTokenInt(line.cached_tokens_included_at_same_rate) ??
                              line.cached_tokens_included_at_same_rate,
                          ])}
                        </p>
                      )}
                    </div>
                  ))}
                  {settledTotalNanos != null && (
                    <div className="flex items-baseline justify-between gap-4 pt-3 font-medium">
                      <span className="text-foreground">{uiT('Total charged', '实际扣款')}</span>
                      <span className="shrink-0 tabular-nums text-foreground">
                        {money(settledTotalNanos, currency)}
                      </span>
                    </div>
                  )}
                </div>
              ) : (
                <div className="divide-y divide-border">
                  {chargeReceipt.result.promptTokens != null && (
                    <div className="flex items-baseline justify-between gap-4 py-2.5">
                      <span className="text-foreground">
                        {uiF('Input {0} tokens', [
                          chargeReceipt.result.promptTokens.toLocaleString(locale),
                        ])}
                      </span>
                      <span className="shrink-0 text-muted-foreground tabular-nums">—</span>
                    </div>
                  )}
                  {chargeReceipt.result.completionTokens != null && (
                    <div className="flex items-baseline justify-between gap-4 py-2.5">
                      <span className="text-foreground">
                        {uiF('Output {0} tokens', [
                          chargeReceipt.result.completionTokens.toLocaleString(locale),
                        ])}
                      </span>
                      <span className="shrink-0 text-muted-foreground tabular-nums">—</span>
                    </div>
                  )}
                  {settledTotalNanos != null && (
                    <div className="flex items-baseline justify-between gap-4 pt-3 font-medium">
                      <span className="text-foreground">{uiT('Total charged', '实际扣款')}</span>
                      <span className="shrink-0 tabular-nums text-foreground">
                        {money(settledTotalNanos, currency)}
                      </span>
                    </div>
                  )}
                  {chargeReceipt.error && (
                    <p role="alert" className="pt-2 text-xs text-muted-foreground">
                      {chargeReceipt.error}
                    </p>
                  )}
                </div>
              )}
            </div>
          );
        })()}
        <DialogFooter>
          <Button type="button" onClick={() => setChargeReceipt(null)}>
            {uiT('Close', '关闭')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <PlaygroundModelPickerDialog
      open={modelPickerOpen}
      onOpenChange={setModelPickerOpen}
      initialMode={modelPickerInitialMode}
      onCloseRestoreFocus={event => {
        const shouldFocusTextarea = restoreTextareaOnCloseRef.current;
        restoreTextareaOnCloseRef.current = false;
        if (shouldFocusTextarea) {
          event.preventDefault();
          focusPromptAtSavedCaret();
          scheduleSafeFocusReturn(() => focusPromptAtSavedCaret());
          return;
        }
        applyFocusReturnOnClose(event, () =>
          modelPickerOpener.current?.isConnected
            ? modelPickerOpener.current
            : focusPromptAtSavedCaret() ?? modelPickerFallback.current,
        );
      }}
      usableModels={usableModels}
      selectedModels={selectedModels}
      maxModels={maxComparisonModels}
      unverifiedModels={unverifiedModels}
      catalogModels={dashboard.models}
      rateDetailsForModel={rateDetailsForModel}
      modelsLoading={modelsLoading}
      modelsError={modelsError}
      query={modelQuery}
      onQueryChange={setModelQuery}
      category={modelCategory}
      onCategoryChange={setModelCategory}
      onSelectSingleModel={selectSingleModel}
      onApplyComparison={applyComparisonModels}
    />
  </div>;
}
