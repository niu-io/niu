import { useState, type MutableRefObject, type ReactNode, type RefObject } from 'react';
import { Link } from 'react-router';
import { IconCheck, IconCopy, IconTerminal2 } from '@tabler/icons-react';
import type { GatewayAdmissionDenial } from '@niu-io/sdk/admin';
import { Sheet, SheetContent, SheetHeader, SheetFooter, SheetTitle, SheetDescription } from '@/components/ui/sheet';
import { Button } from '@/components/ui/button';
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert';
import { policyUrl, usePublicPolicies } from '@/features/policies/policies';
import { FormSectionSkeleton } from '@/components/PageSkeletons';
import ProviderLogo from '@/components/ProviderLogo';
import { catalogTitle, modelIdentity } from '@/lib/providers';
import { executionStatusLabel as statusLabel } from '@/lib/request-status';
import { formatUnitAtoms } from '@/lib/money';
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
  customer_hold_status?: 'active' | 'closed' | 'none';
  customer_charge_status: 'charged' | 'pending' | 'unpriced' | 'not_charged' | string;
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
function PendingCharge({ request }: { request: GatewayRequest }) {
  const { t } = useUILocale();
  const policies = usePublicPolicies();
  const contact = policies?.published_revision ? policies.settings : null;
  const support = policyUrl(contact?.support_url);
  const email = contact?.email;
  const hold = request.customer_hold_status;
  return (
    <Alert role="note" className="[overflow-wrap:anywhere]">
      <AlertTitle>
        {hold === 'active' ? t('Temporary hold active', '额度仍在预留中')
          : hold === 'closed' ? t('Hold released', '预留已解除')
          : hold === 'none' ? t('No hold recorded', '无预留记录')
          : t('Hold status unavailable', '无法核实预留状态')}
      </AlertTitle>
      <AlertDescription className="grid gap-2">
        <p>{t(
          'The final charge is unknown. Check activity before retrying. A retry may incur an additional charge.',
          '最终费用尚未确认。重试可能产生另一笔费用，请先核对请求记录。',
        )}</p>
        <p>{t('For help, share the request reference and time with the operator.', '如需协助，请向运营方提供请求编号和时间。')}{' '}
          {support ? (
            <a className="underline" href={support} rel="noopener noreferrer" target="_blank">{t('Contact support', '联系支持')}</a>
          ) : email ? (
            <a className="underline" href={`mailto:${encodeURIComponent(email).replace('%40', '@')}`}>{email}</a>
          ) : policies !== undefined && t('No support contact is available here.', '此处暂无可用的支持联系方式。')}
        </p>
      </AlertDescription>
    </Alert>
  );
}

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
  const reference = selectedRequest?.reference;
  const readableReference = reference && /^run-[1-9][0-9]{0,18}$/.test(reference) ? reference : null;
  const replayCurl = selectedRequest && payload ? buildReplayCurl(payload.request, selectedRequest.model) : null;
  return <Sheet open={Boolean(selectedRequest)} onOpenChange={open => { if (!open) onClose(); }}>
    <SheetContent className="w-full gap-0 overflow-hidden sm:max-w-xl" onOpenAutoFocus={event => {
      event.preventDefault();
      detailHeading.current?.focus({ preventScroll: true });
    }} onCloseAutoFocus={event => {
      if (requestOpener.current?.isConnected) { event.preventDefault(); requestOpener.current.focus({ preventScroll: true }); }
      requestOpener.current = null;
    }}>
      <SheetHeader className="shrink-0 pr-12"><SheetTitle ref={detailHeading} tabIndex={-1}>{uiT("Request details")}</SheetTitle><SheetDescription className="flex min-w-0 items-center gap-2 break-all">{selectedRequest && <ProviderLogo provider={modelIdentity({ id: selectedRequest.model })} size="small" />}{selectedRequest && <>{catalogTitle(selectedRequest.model)}{catalogTitle(selectedRequest.model) !== selectedRequest.model && <span className="text-xs text-muted-foreground">({selectedRequest.model})</span>}</>}</SheetDescription></SheetHeader>
      {selectedRequest && <div ref={detailSheet} role="region" tabIndex={0} className="min-h-0 flex-1 overflow-y-auto p-6 space-y-6 focus-visible:outline-2 focus-visible:outline-ring focus-visible:-outline-offset-2" aria-label={uiT("Request detail content")}>
        <div className="request-detail-metrics">
          <div><span>{requestDurationLabel(selectedRequest)}</span><strong>{requestLatency(selectedRequest)}</strong></div>
          <div><span>{uiT("Customer charge")}</span><strong>{requestCharge(selectedRequest)}</strong>{selectedRequest.customer_unit_charge != null && BigInt(selectedRequest.customer_unit_charge.restored_atoms) > 0n && <small className="text-xs text-muted-foreground">{uiF("Refunded {0}", [formatUnitAtoms(selectedRequest.customer_unit_charge.restored_atoms, unitLabel(selectedRequest.customer_unit_charge), selectedRequest.customer_unit_charge.display_precision)])}</small>}</div>
          {selectedRequest.request_kind !== 'video' && <>
          <div><span>{uiT("Input tokens")}</span><strong className="break-all">{selectedRequest.prompt_tokens == null ? '—' : BigInt(selectedRequest.prompt_tokens).toLocaleString(readUILocale())}</strong><small className="text-xs text-muted-foreground">{uiT("Cached:")}{" "}{selectedRequest.cached_input_tokens == null ? uiT("Unknown") : BigInt(selectedRequest.cached_input_tokens).toLocaleString(readUILocale())}</small></div>
          <div><span>{uiT("Output tokens")}</span><strong className="break-all">{selectedRequest.completion_tokens == null ? '—' : BigInt(selectedRequest.completion_tokens).toLocaleString(readUILocale())}</strong><small className="text-xs text-muted-foreground">{uiT("Reasoning:")}{" "}{selectedRequest.reasoning_output_tokens == null ? uiT("Unknown") : BigInt(selectedRequest.reasoning_output_tokens).toLocaleString(readUILocale())}</small></div>
          </>}
        </div>
        {readableReference && <div className="flex flex-wrap items-center gap-2 text-sm">
          <span className="text-muted-foreground">{uiT('Request reference', '请求编号')}</span>
          <span className="font-mono">{readableReference}</span>
          <Button variant="ghost" size="icon-xs" type="button" aria-label={uiT('Copy request reference', '复制请求编号')} onClick={() => void copyText('reference', readableReference)}>
            {copiedField === 'reference' ? <IconCheck aria-hidden="true" /> : <IconCopy aria-hidden="true" />}
          </Button>
        </div>}
        {selectedRequest.customer_charge_status === 'pending' && <PendingCharge request={selectedRequest} />}
        {/* Admission refusals are request records, not saved video jobs. */}
        {selectedRequest.request_kind === 'video' && !selectedRequest.admission_denial && <div className="grid justify-items-start gap-2"><p className="text-sm text-muted-foreground">{uiT("Video generation is asynchronous. Inspect saved status, lifecycle timing and the original charge in Video.")}</p><Button asChild variant="outline"><Link to={`/generations?${new URLSearchParams({workspace:workspaceSegment,mode:'video',job:selectedRequest.attempt_id,...(selectedRequest.api_key_id ? {key:keyPublicSlug(selectedRequest.api_key_id) ?? selectedRequest.api_key_id}:{})})}`}>{uiT("Open video result")}</Link></Button></div>}
        {selectedRequest.request_kind !== 'video' && <RequestTiming timing={selectedRequest.timing} outputTokens={selectedRequest.completion_tokens} />}
        <RequestGuardrails
          key={`${token}:${organization}:${project}:${selectedRequest.attempt_id}`}
          token={token}
          endpoint={`/api/v1/workspaces/${project}/requests/${selectedRequest.attempt_id}/guardrails`}
          historyPath={`${workspaceRoot}/guardrails?tab=history`}
        />
        <div className="gateway-request-detail"><h3 className="mb-3 text-sm font-medium">{uiT("Overview")}</h3><dl>{admissionDenial && <div><dt>{uiT("Failure reason")}</dt><dd>{admissionDenial.kind === 'key_request_rate_exceeded' ? uiT("API key request rate limit reached") : uiT("API key request rate is zero")}<span className="block">{uiT("Gateway 429")}</span></dd></div>}{selectedRequest.failure && <div><dt>{uiT("Failure reason")}</dt><dd>{uiT(failureDescriptions[selectedRequest.failure.kind] ?? "Not reported")}{Number.isInteger(selectedRequest.failure.upstream_http_status) && selectedRequest.failure.upstream_http_status! >= 100 && selectedRequest.failure.upstream_http_status! <= 599 && <span className="block">{uiT("Provider")}{" "}{selectedRequest.failure.upstream_http_status}</span>}{selectedRequest.failure.transport_phase && <span className="block text-xs text-muted-foreground">{uiT("Phase:", "阶段：")}{" "}{selectedRequest.failure.transport_phase}</span>}</dd></div>}<div><dt>{uiT("Provider model")}</dt><dd>{selectedRequest.provider_model ?? <>{uiT("Not reported")}<span className="block text-xs text-muted-foreground">{uiT("The Provider did not report a model identity for this request.", "供应商未报告此请求的模型身份。")}</span></>}</dd></div><div><dt>{uiT("Provider status")}</dt><dd>{statusLabel(selectedRequest.execution)}</dd></div>{selectedRequest.request_kind !== 'video' && <div><dt>{uiT("Finish reason")}</dt><dd>{selectedRequest.finish_reasons?.length ? selectedRequest.finish_reasons.map(choice => <span className="block" key={choice.index}>{selectedRequest.finish_reasons!.length > 1 ? uiF("Choice {0}: ", [choice.index + 1]) : ''}{uiT({stop: 'Stopped', length: 'Token limit reached', tool_calls: 'Tool calls', content_filter: 'Content filter', function_call: 'Function call'}[choice.reason] ?? "Unknown")}</span>) : uiT("Not reported")}</dd></div>}{selectedRequest.timing?.http_status != null && <div><dt>{uiT("Delivery status")}</dt><dd>{selectedRequest.timing.http_status}</dd></div>}<div><dt>{uiT("Time")}</dt><dd>{timestamp(selectedRequest.created_at)}</dd></div><div><dt>{requestedKeyName ? uiT("Requested API key") : uiT("API key")}</dt><dd>{selectedRequest.key_name ?? requestedKeyName ?? uiT("Unknown")}</dd></div>{selectedRequest.task_id && <div><dt>{uiT("Task ID", "任务 ID")}</dt><dd className="flex flex-wrap items-center gap-1.5"><code className="break-all font-mono text-xs">{selectedRequest.task_id}</code><Button type="button" variant="ghost" size="icon-xs" aria-label={uiT("Copy task ID", "复制任务 ID")} title={uiT("Copy task ID", "复制任务 ID")} onClick={() => void copyText('task', selectedRequest.task_id!)}>{copiedField === 'task' ? <IconCheck size={13} aria-hidden="true" /> : <IconCopy size={13} aria-hidden="true" />}</Button></dd></div>}</dl><div className="mt-4 flex flex-wrap items-center gap-2"><Button type="button" variant="outline" size="sm" onClick={() => void copyText('attempt', selectedRequest.attempt_id)}>{copiedField === 'attempt' ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}<span>{copiedField === 'attempt' ? uiT("Copied attempt ID", "已复制尝试 ID") : uiT("Copy attempt ID", "复制尝试 ID")}</span></Button><Button type="button" variant="outline" size="sm" onClick={() => void copyText('operation', selectedRequest.operation_id)}>{copiedField === 'operation' ? <IconCheck size={14} aria-hidden="true" /> : <IconCopy size={14} aria-hidden="true" />}<span>{copiedField === 'operation' ? uiT("Copied operation ID", "已复制操作 ID") : uiT("Copy operation ID", "复制操作 ID")}</span></Button><Button asChild variant="outline" size="sm"><Link to={`${workspaceRoot}/executions?operationId=${encodeURIComponent(selectedRequest.operation_id)}`} onClick={onClose}>{uiT("View retry chain", "查看重试链")}</Link></Button></div>{selectedRequest.failure && <div className="mt-4 space-y-2"><h4 className="text-sm font-medium">{uiT("Next steps")}</h4><p className="text-sm text-muted-foreground">{failureNextStep(selectedRequest.failure)}</p><div className="flex flex-wrap gap-2"><Button asChild variant="outline" size="sm"><Link to={`${workspaceRoot}/executions?modelAlias=${encodeURIComponent(selectedRequest.model)}`}>{uiT("View requests for this model")}</Link></Button></div></div>}</div>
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
      {selectedRequest && <SheetFooter className="shrink-0 flex-row justify-between">
          <Button variant="outline" size="sm" disabled={!canGoPrevious} onClick={onPrevious}>{uiT("Previous request")}</Button>
          <Button variant="outline" size="sm" disabled={!canGoNext} onClick={onNext}>{uiT("Next request")}</Button>
      </SheetFooter>}
    </SheetContent>
  </Sheet>;
}
