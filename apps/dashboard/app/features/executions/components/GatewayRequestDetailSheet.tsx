import { useState, type MutableRefObject, type ReactNode, type RefObject } from 'react';
import { Link } from 'react-router';
import { IconCheck, IconChevronDown, IconCopy, IconTerminal2 } from '@tabler/icons-react';
import type { GatewayAdmissionDenial } from '@niu-io/sdk/admin';
import { Sheet, SheetContent, SheetHeader, SheetFooter, SheetTitle, SheetDescription } from '@/components/ui/sheet';
import { Button } from '@/components/ui/button';
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import ProviderLogo from '@/components/ProviderLogo';
import { catalogTitle, modelIdentity } from '@/lib/providers';
import { executionStatusLabel as statusLabel } from '@/lib/request-status';
import { formatUnitAtoms, money } from '@/lib/money';
import { readLocale as readUILocale, useLocale as useUILocale } from '@/shell/ui-locale';
import RequestTiming, { type RequestTimings } from './RequestTiming';
import RequestGuardrails from './RequestGuardrails';
import RequestContent from './RequestContent';

export type TaskEvidence = {
  execution_id: string;
  source: string;
  record_id: string;
  coverage: 'complete' | 'partial' | 'unknown';
  outcomes: Array<{
    authority: 'agent_claim' | 'deterministic_validator' | 'human_acceptance';
    result: 'accepted' | 'rejected' | 'inconclusive';
  }>;
};

export type UnitChargeDetail = {
  definition_revision: string;
  name?: string;
  unit_name?: string;
  display_precision: number;
  atoms_per_unit: string;
  charged_atoms: string;
  restored_atoms: string;
  net_atoms: string;
};

export type GatewayRequest = {
  admission_denial?: GatewayAdmissionDenial | null;
  request_kind?: 'video' | 'inference';
  attempt_id: string;
  reference?: string;
  operation_id: string;
  api_key_id: string | null;
  key_name: string | null;
  invocation_source?: 'api_key' | 'workspace_session' | 'unattributed' | string;
  task_id: string | null;
  task_evidence: TaskEvidence | null;
  model: string;
  provider_model: string | null;
  created_at: string;
  dispatched_at: string | null;
  completed_at: string | null;
  duration_ms: number | null;
  timing?: RequestTimings | null;
  execution: string;
  failure?: { kind: string; upstream_http_status: number | null; transport_phase?: string | null } | null;
  output_guardrail_outcome?: 'allowed' | 'redacted' | 'blocked' | 'indeterminate' | null;
  customer_charge_currency: string | null;
  customer_charge_nanos: string | null;
  customer_unit_charge?: UnitChargeDetail | null;
  customer_charge_status: 'charged' | 'pending' | 'unpriced' | 'not_charged' | string;
  outstanding_hold_nanos?: string | null;
  outstanding_hold_currency?: string | null;
  subsequent_success_at?: string | null;
  usage_confidence: string;
  prompt_tokens: string | null;
  completion_tokens: string | null;
  cached_input_tokens?: string | null;
  reasoning_output_tokens?: string | null;
  finish_reasons?: Array<{ index: number; reason: 'stop' | 'length' | 'tool_calls' | 'content_filter' | 'function_call' }> | null;
};

export type GatewayRequestPayload = {
  request: unknown;
  response: string;
  content_type: string;
  complete: boolean;
  truncated: boolean;
  expires_at: string;
};

export const failureDescriptions: Record<string, string> = {
  upstream_http_error: 'The Provider rejected the request.',
  upstream_region_unavailable: 'This model is unavailable in the upstream account’s region.',
  upstream_account_restricted: 'The upstream account is restricted for this service. Contact the Provider to restore access.',
  upstream_timeout: 'The upstream request exceeded its deadline.',
  response_stream_cancelled: 'Response delivery ended before the stream completed. This does not confirm that the Provider stopped processing.',
  upstream_connection_error: 'Could not connect to the upstream service.',
  upstream_transport_error: 'The upstream request failed during transport.',
  upstream_invalid_response: 'The upstream service returned an invalid response.',
};

export function unitLabel(item: { name?: string; unit_name?: string }): string {
  return item.name || item.unit_name || 'Credits';
}

function shellEscapeSingle(value: string): string {
  return `'${value.replace(/'/g, `'\\''`)}'`;
}

export function buildReplayCurl(requestPayload: unknown, modelAlias: string): string | null {
  if (!requestPayload || typeof requestPayload !== 'object' || Array.isArray(requestPayload)) {
    return null;
  }
  const body = requestPayload as Record<string, unknown>;
  const origin = typeof window !== 'undefined' && window.location?.origin ? window.location.origin : 'https://niu.io';
  let path = '/v1/chat/completions';
  const extraHeaders: string[] = [];
  if (Array.isArray(body.contents)) {
    const encodedModel = modelAlias.split('/').map(encodeURIComponent).join('/');
    path = `/v1beta/models/${encodedModel}:generateContent`;
  } else if (typeof body.max_tokens === 'number' && Array.isArray(body.messages) && ('system' in body || 'thinking' in body || !('stream_options' in body) && Array.isArray((body.messages[0] as Record<string, unknown> | undefined)?.content))) {
    // Distinguish Anthropic Messages only when explicit Anthropic-only keys are present.
    if ('system' in body || 'thinking' in body || 'anthropic_version' in body || 'top_k' in body || 'stop_sequences' in body) {
      path = '/v1/messages';
      extraHeaders.push('-H "anthropic-version: 2023-06-01"');
    }
  } else if ('input' in body && !('messages' in body)) {
    path = 'encoding_format' in body || 'dimensions' in body ? '/v1/embeddings' : '/v1/responses';
  }
  const serialized = JSON.stringify(body, null, 2);
  const lines = [
    `curl ${shellEscapeSingle(`${origin}${path}`)} \\`,
    `  -H "Authorization: Bearer $NIU_API_KEY" \\`,
    `  -H "Content-Type: application/json" \\`,
    ...extraHeaders.map(header => `  ${header} \\`),
    `  -d ${shellEscapeSingle(serialized)}`,
  ];
  return lines.join('\n');
}

/** Slide-over detail sheet showing timing, billing, guardrails, metadata, and captured request/response payloads. */
export default function GatewayRequestDetailSheet({
  selectedRequest,
  onClose,
  detailHeading,
  detailSheet,
  requestOpener,
  requestDurationLabel,
  requestLatency,
  requestCharge,
  workspaceSegment,
  workspaceRoot,
  keyPublicSlug,
  token,
  organization,
  project,
  admissionDenial,
  failureNextStep,
  timestamp,
  requestedKeyName,
  payloadLoading,
  payloadOwner,
  payloadIdentity,
  payloadError,
  onRetryPayload,
  payload,
  canGoPrevious,
  canGoNext,
  onPrevious,
  onNext,
}: {
  selectedRequest: GatewayRequest | undefined;
  onClose: () => void;
  detailHeading: RefObject<HTMLHeadingElement | null>;
  detailSheet: RefObject<HTMLDivElement | null>;
  requestOpener: MutableRefObject<HTMLElement | null>;
  requestDurationLabel: (item: GatewayRequest) => string;
  requestLatency: (item: GatewayRequest) => string;
  requestCharge: (item: GatewayRequest) => ReactNode;
  workspaceSegment: string;
  workspaceRoot: string;
  keyPublicSlug: (id: string) => string | undefined;
  token: string;
  organization: string;
  project: string;
  admissionDenial: GatewayAdmissionDenial | null;
  failureNextStep: (failure: { kind: string; upstream_http_status?: number | null }) => string;
  timestamp: (value: string) => string;
  requestedKeyName: string | null;
  payloadLoading: boolean;
  payloadOwner: string;
  payloadIdentity: string;
  payloadError: string;
  onRetryPayload: () => void;
  payload: GatewayRequestPayload | null;
  canGoPrevious: boolean;
  canGoNext: boolean;
  onPrevious: () => void;
  onNext: () => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const [copiedField, setCopiedField] = useState<string>('');
  const [detailsOpen, setDetailsOpen] = useState(false);
  async function copyText(field: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedField(field);
      window.setTimeout(() => {
        setCopiedField(current => (current === field ? '' : current));
      }, 2000);
    } catch {
      // Clipboard write may be blocked in non-secure contexts.
    }
  }
  const replayCurl = selectedRequest && payload ? buildReplayCurl(payload.request, selectedRequest.model) : null;
  const showNavigation = canGoPrevious || canGoNext;
  const isWorkspaceSession =
    !selectedRequest?.key_name &&
    !requestedKeyName &&
    selectedRequest?.invocation_source === 'workspace_session';
  const modelHeading = selectedRequest ? catalogTitle(selectedRequest.model) : '';
  const hasSecondaryModelId = Boolean(
    selectedRequest &&
      modelHeading &&
      modelHeading !== selectedRequest.model &&
      modelHeading.toLowerCase() !== selectedRequest.model.split('/').pop()?.toLowerCase(),
  );
  const isIncompleteRequest = Boolean(
    selectedRequest &&
      selectedRequest.execution !== 'confirmed_completed' &&
      !admissionDenial &&
      selectedRequest.request_kind !== 'video',
  );
  const holdCurrency = selectedRequest?.outstanding_hold_currency ?? selectedRequest?.customer_charge_currency ?? 'USD';
  const formatShortTime = (iso: string) => {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return '';
    return new Intl.DateTimeFormat(readUILocale(), { hour: '2-digit', minute: '2-digit', hour12: false }).format(date);
  };
  const incompleteExecutionText = (() => {
    if (!selectedRequest) return '';
    switch (selectedRequest.execution) {
      case 'confirmed_not_executed':
      case 'not_sent':
        return uiT('This request did not execute', '这次请求未执行');
      case 'may_have_executed':
        return uiT('Execution not yet confirmed', '尚未确认是否执行');
      case 'delivery_failed':
        return uiT('Response delivery interrupted', '响应传输中断');
      case 'output_withheld':
        return uiT('Output withheld', '输出已拦截');
      default:
        return statusLabel(selectedRequest.execution);
    }
  })();
  const incompleteChargeText: ReactNode = (() => {
    if (!selectedRequest) return '';
    if (selectedRequest.customer_charge_status === 'not_charged') {
      return money('0', holdCurrency);
    }
    if (selectedRequest.customer_charge_status === 'pending') {
      return uiT('Pending settlement');
    }
    return requestCharge(selectedRequest);
  })();
  const subsequentSuccessTime = selectedRequest?.subsequent_success_at ? formatShortTime(selectedRequest.subsequent_success_at) : '';
  return <Sheet open={Boolean(selectedRequest)} onOpenChange={open => { if (!open) { setDetailsOpen(false); onClose(); } }}>
    <SheetContent className="w-full gap-0 overflow-hidden sm:max-w-xl" onOpenAutoFocus={event => {
      event.preventDefault();
      detailHeading.current?.focus({ preventScroll: true });
    }} onCloseAutoFocus={event => {
      if (requestOpener.current?.isConnected) { event.preventDefault(); requestOpener.current.focus({ preventScroll: true }); }
      requestOpener.current = null;
    }}>
      <SheetHeader className="shrink-0 pr-12">
        <SheetTitle ref={detailHeading} tabIndex={-1}>
          {isIncompleteRequest ? uiT("Request did not complete", "请求未完成") : uiT("Request details")}
        </SheetTitle>
        {isIncompleteRequest ? (
          <SheetDescription className="sr-only">{modelHeading}</SheetDescription>
        ) : (
          <SheetDescription className="flex min-w-0 items-center gap-2">
            {selectedRequest && <ProviderLogo provider={modelIdentity({ id: selectedRequest.model })} size="small" />}
            {selectedRequest && (
              <span className="min-w-0 break-words font-medium text-foreground">
                {modelHeading}
                {hasSecondaryModelId && (
                  <span className="ml-1.5 text-xs font-normal text-muted-foreground">({selectedRequest.model})</span>
                )}
              </span>
            )}
          </SheetDescription>
        )}
      </SheetHeader>
      {selectedRequest && isIncompleteRequest ? (
        <div ref={detailSheet} role="region" tabIndex={0} className="min-h-0 flex-1 overflow-y-auto px-6 py-4 focus-visible:outline-2 focus-visible:outline-ring focus-visible:-outline-offset-2" aria-label={uiT("Request detail content")}>
          <dl className="divide-y divide-border text-sm">
            <div className="flex items-baseline justify-between gap-4 py-3.5">
              <dt className="shrink-0 text-muted-foreground">{uiT("Model")}</dt>
              <dd className="min-w-0 break-words text-right font-medium text-foreground">{modelHeading}</dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-3.5">
              <dt className="shrink-0 text-muted-foreground">{uiT("Request time", "请求时间")}</dt>
              <dd className="min-w-0 text-right font-medium tabular-nums text-foreground">{timestamp(selectedRequest.created_at)}</dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-3.5">
              <dt className="shrink-0 text-muted-foreground">{uiT("Execution", "执行情况")}</dt>
              <dd className="min-w-0 text-right font-medium text-foreground">{incompleteExecutionText}</dd>
            </div>
            <div className="flex items-baseline justify-between gap-4 py-3.5">
              <dt className="shrink-0 text-muted-foreground">{uiT("Actual charge", "实际扣款")}</dt>
              <dd className="min-w-0 text-right font-medium tabular-nums text-foreground">{incompleteChargeText}</dd>
            </div>
            {selectedRequest.outstanding_hold_nanos != null && (
              <div className="flex items-baseline justify-between gap-4 py-3.5">
                <dt className="shrink-0 text-muted-foreground">{uiT("Remaining hold", "仍冻结的金额")}</dt>
                <dd className="min-w-0 text-right font-medium tabular-nums text-foreground">{money(selectedRequest.outstanding_hold_nanos, holdCurrency)}</dd>
              </div>
            )}
            {subsequentSuccessTime && (
              <div className="flex items-baseline justify-between gap-4 py-3.5">
                <dt className="shrink-0 text-muted-foreground">{uiT("Subsequent request", "后续请求")}</dt>
                <dd className="min-w-0 text-right font-medium tabular-nums text-foreground">{uiF("Succeeded at {0}", [subsequentSuccessTime])}</dd>
              </div>
            )}
          </dl>
        </div>
      ) : selectedRequest && <div ref={detailSheet} role="region" tabIndex={0} className="min-h-0 flex-1 overflow-y-auto p-6 space-y-6 focus-visible:outline-2 focus-visible:outline-ring focus-visible:-outline-offset-2" aria-label={uiT("Request detail content")}>
        <div className="request-detail-metrics">
          <div><span>{requestDurationLabel(selectedRequest)}</span><strong>{requestLatency(selectedRequest)}</strong></div>
          <div><span>{uiT("Customer charge")}</span><strong>{requestCharge(selectedRequest)}</strong>{selectedRequest.customer_unit_charge != null && BigInt(selectedRequest.customer_unit_charge.restored_atoms) > 0n && <small className="text-xs text-muted-foreground">{uiF("Refunded {0}", [formatUnitAtoms(selectedRequest.customer_unit_charge.restored_atoms, unitLabel(selectedRequest.customer_unit_charge), selectedRequest.customer_unit_charge.display_precision)])}</small>}{selectedRequest.customer_charge_status === 'pending' && <small className="text-xs text-muted-foreground">{uiT("Outcome or usage is unconfirmed; not counted as zero.", "结果或用量尚未确认，暂未结算也不记为零费用。")}</small>}</div>
          {selectedRequest.request_kind !== 'video' && <>
          <div><span>{uiT("Input tokens")}</span><strong className="tabular-nums">{selectedRequest.prompt_tokens == null ? '—' : BigInt(selectedRequest.prompt_tokens).toLocaleString(readUILocale())}</strong>{selectedRequest.cached_input_tokens != null && <small className="text-xs text-muted-foreground">{uiT("Cached:")}{" "}{BigInt(selectedRequest.cached_input_tokens).toLocaleString(readUILocale())}</small>}</div>
          <div><span>{uiT("Output tokens")}</span><strong className="tabular-nums">{selectedRequest.completion_tokens == null ? '—' : BigInt(selectedRequest.completion_tokens).toLocaleString(readUILocale())}</strong>{selectedRequest.reasoning_output_tokens != null && <small className="text-xs text-muted-foreground">{uiT("Reasoning:")}{" "}{BigInt(selectedRequest.reasoning_output_tokens).toLocaleString(readUILocale())}</small>}</div>
          </>}
        </div>
        {/* Admission refusals are request records, not saved video jobs. */}
        {selectedRequest.request_kind === 'video' && !selectedRequest.admission_denial && <div className="grid justify-items-start gap-2"><p className="text-sm text-muted-foreground">{uiT("Video generation is asynchronous. Inspect saved status, lifecycle timing and the original charge in Video.")}</p><Button asChild variant="outline"><Link to={`/generations?${new URLSearchParams({workspace:workspaceSegment,mode:'video',job:selectedRequest.attempt_id,...(selectedRequest.api_key_id ? {key:keyPublicSlug(selectedRequest.api_key_id) ?? selectedRequest.api_key_id}:{})})}`}>{uiT("Open video result")}</Link></Button></div>}
        <RequestGuardrails
          key={`${token}:${organization}:${project}:${selectedRequest.attempt_id}`}
          token={token}
          endpoint={`/api/v1/workspaces/${project}/requests/${selectedRequest.attempt_id}/guardrails`}
          historyPath={`${workspaceRoot}/guardrails?tab=history`}
        />
        <div className="gateway-request-detail">
          <h3 className="mb-3 text-sm font-medium">{uiT("Overview")}</h3>
          <dl>
            {admissionDenial && <div><dt>{uiT("Failure reason")}</dt><dd>{admissionDenial.kind === 'key_request_rate_exceeded' ? uiT("API key request rate limit reached") : uiT("API key request rate is zero")}<span className="block">{uiT("Gateway 429")}</span></dd></div>}
            {selectedRequest.failure && <div><dt>{uiT("Failure reason")}</dt><dd>{uiT(failureDescriptions[selectedRequest.failure.kind] ?? "Not reported")}{Number.isInteger(selectedRequest.failure.upstream_http_status) && selectedRequest.failure.upstream_http_status! >= 100 && selectedRequest.failure.upstream_http_status! <= 599 && <span className="block">{uiT("Provider")}{" "}{selectedRequest.failure.upstream_http_status}</span>}{selectedRequest.failure.transport_phase && <span className="block text-xs text-muted-foreground">{uiT("Phase:", "阶段：")}{" "}{selectedRequest.failure.transport_phase}</span>}</dd></div>}
            <div><dt>{uiT("Status")}</dt><dd>{statusLabel(selectedRequest.execution)}</dd></div>
            {selectedRequest.timing?.http_status != null && <div><dt>{uiT("Delivery status")}</dt><dd>{selectedRequest.timing.http_status}</dd></div>}
            <div><dt>{uiT("Time")}</dt><dd>{timestamp(selectedRequest.created_at)}</dd></div>
            <div>
              <dt>{isWorkspaceSession ? uiT("Source", "来自") : requestedKeyName ? uiT("Requested API key") : selectedRequest.key_name ? uiT("API key") : uiT("Source", "来自")}</dt>
              <dd>{isWorkspaceSession ? uiT("Workspace chat", "工作空间对话") : selectedRequest.key_name ?? requestedKeyName ?? uiT("Unattributed historical record", "历史未归属记录")}</dd>
            </div>
            {selectedRequest.task_id && <div><dt>{uiT("Task ID", "任务 ID")}</dt><dd className="flex flex-wrap items-center gap-1.5"><code className="break-all font-mono text-xs">{selectedRequest.task_id}</code><Button type="button" variant="ghost" size="icon-xs" aria-label={uiT("Copy task ID", "复制任务 ID")} title={uiT("Copy task ID", "复制任务 ID")} onClick={() => void copyText('task', selectedRequest.task_id!)}>{copiedField === 'task' ? <IconCheck size={13} aria-hidden="true" /> : <IconCopy size={13} aria-hidden="true" />}</Button></dd></div>}
          </dl>
          <Collapsible open={detailsOpen || selectedRequest.timing?.complete === false} onOpenChange={setDetailsOpen} className="mt-4 border-t border-border pt-3">
            <CollapsibleTrigger asChild>
              <Button type="button" variant="ghost" size="sm" className="h-auto px-0 text-xs text-muted-foreground hover:bg-transparent hover:text-foreground">
                <IconChevronDown size={14} aria-hidden="true" className={`transition-transform ${detailsOpen ? 'rotate-180' : ''}`} />
                <span>{uiT("Timing & cache details", "查看耗时与缓存")}</span>
              </Button>
            </CollapsibleTrigger>
            <CollapsibleContent className="mt-3 space-y-4">
              {selectedRequest.request_kind !== 'video' && <RequestTiming timing={selectedRequest.timing} outputTokens={selectedRequest.completion_tokens} />}
              <dl>
                {selectedRequest.request_kind !== 'video' && (
                  <>
                    <div><dt>{uiT("Cached input", "缓存输入")}</dt><dd>{selectedRequest.cached_input_tokens == null ? uiT("Not reported") : BigInt(selectedRequest.cached_input_tokens).toLocaleString(readUILocale())}</dd></div>
                    <div><dt>{uiT("Reasoning output", "推理输出")}</dt><dd>{selectedRequest.reasoning_output_tokens == null ? uiT("Not reported") : BigInt(selectedRequest.reasoning_output_tokens).toLocaleString(readUILocale())}</dd></div>
                    <div><dt>{uiT("Finish reason")}</dt><dd>{selectedRequest.finish_reasons?.length ? selectedRequest.finish_reasons.map(choice => <span className="block" key={choice.index}>{selectedRequest.finish_reasons!.length > 1 ? uiF("Choice {0}: ", [choice.index + 1]) : ''}{uiT({stop: 'Stopped', length: 'Token limit reached', tool_calls: 'Tool calls', content_filter: 'Content filter', function_call: 'Function call'}[choice.reason] ?? "Unknown")}</span>) : uiT("Not reported")}</dd></div>
                  </>
                )}
                <div><dt>{uiT("Provider model")}</dt><dd>{selectedRequest.provider_model ?? uiT("Not reported")}</dd></div>
              </dl>
              <div className="flex flex-wrap items-center gap-2">
                <Button type="button" variant="outline" size="sm" onClick={() => void copyText('attempt', selectedRequest.attempt_id)}>{copiedField === 'attempt' ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}<span>{copiedField === 'attempt' ? uiT("Copied attempt ID", "已复制尝试 ID") : uiT("Copy attempt ID", "复制尝试 ID")}</span></Button>
                <Button type="button" variant="outline" size="sm" onClick={() => void copyText('operation', selectedRequest.operation_id)}>{copiedField === 'operation' ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}<span>{copiedField === 'operation' ? uiT("Copied operation ID", "已复制操作 ID") : uiT("Copy operation ID", "复制操作 ID")}</span></Button>
                <Button asChild variant="outline" size="sm"><Link to={`${workspaceRoot}/executions?operationId=${encodeURIComponent(selectedRequest.operation_id)}`} onClick={onClose}>{uiT("View retry chain", "查看重试链")}</Link></Button>
              </div>
            </CollapsibleContent>
          </Collapsible>
          {selectedRequest.failure && <div className="mt-4 space-y-2"><h4 className="text-sm font-medium">{uiT("Next steps")}</h4><p className="text-sm text-muted-foreground">{failureNextStep(selectedRequest.failure)}</p><div className="flex flex-wrap gap-2"><Button asChild variant="outline" size="sm"><Link to={`${workspaceRoot}/executions?modelAlias=${encodeURIComponent(selectedRequest.model)}`}>{uiT("View requests for this model")}</Link></Button></div></div>}
        </div>
        {payloadLoading || payloadOwner !== payloadIdentity ? <FormSectionSkeleton fields={3} label={uiT("Loading request content…")} /> : payloadError ? <div className="grid justify-items-start gap-3"><p role="alert">{uiT(payloadError)}</p><Button variant="outline" size="sm" onClick={onRetryPayload}>{uiT("Retry request content")}</Button></div> : payload ? <div className="space-y-4">
          {replayCurl && (
            <div className="flex items-center justify-end">
              <Button type="button" variant="outline" size="sm" onClick={() => void copyText('curl', replayCurl)}>
                {copiedField === 'curl' ? <IconCheck size={14} aria-hidden="true" /> : <IconTerminal2 size={14} aria-hidden="true" />}
                <span>{copiedField === 'curl' ? uiT("Copied cURL", "已复制 cURL") : uiT("Copy as cURL", "复制为 cURL")}</span>
              </Button>
            </div>
          )}
          <RequestContent key={selectedRequest.attempt_id} payload={payload} />
          <p className="text-sm text-muted-foreground">{[payload.truncated ? uiT("Response exceeds the capture limit; only the first 1 MB is shown.") : '', !payload.complete ? uiT("The response did not finish.") : '', `${uiT("Content expires")} ${timestamp(payload.expires_at)}.`].filter(Boolean).join(' ')}</p>
        </div> : <p className="text-sm text-muted-foreground">{uiT("Request and response bodies were not retained or have expired.")}</p>}
      </div>}
      {selectedRequest && (isIncompleteRequest || showNavigation) && (
        <SheetFooter className={isIncompleteRequest ? "shrink-0 flex-col gap-2" : "shrink-0 flex-row justify-between"}>
          {isIncompleteRequest && (
            <Button type="button" className="w-full" onClick={() => { setDetailsOpen(false); onClose(); }}>
              {uiT("Close")}
            </Button>
          )}
          {showNavigation && (
            <div className="flex w-full items-center justify-between gap-2">
              <Button variant="outline" size="sm" disabled={!canGoPrevious} onClick={onPrevious}>{uiT("Previous request")}</Button>
              <Button variant="outline" size="sm" disabled={!canGoNext} onClick={onNext}>{uiT("Next request")}</Button>
            </div>
          )}
        </SheetFooter>
      )}
    </SheetContent>
  </Sheet>;
}
