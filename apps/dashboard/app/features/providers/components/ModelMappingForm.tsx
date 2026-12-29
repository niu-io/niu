import { ApiRequestError } from '@/lib/api-client';
import { formatUserFacingError } from '@/lib/user-facing-error';
import { formatExactNanos, useProbeBudget, type ProbeLimit } from '@/features/providers/use-probe-budget';
import { alternateSources, inventory } from '../model-inventory';
import { DialogFooter } from '@/components/ui/dialog';
import { readLocale as readUILocale } from '@/shell/ui-locale';
import { useLocale as useUILocale } from '@/shell/ui-locale';
import { useEffect, useRef, useState, type ReactNode, type FormEvent } from 'react';
import { IconChevronDown as ChevronDown, IconLoader2 as Loader2 } from "@tabler/icons-react";
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { DropdownMenu, DropdownMenuTrigger, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu';
import VideoSchemaEditor from './VideoSchemaEditor';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import ProviderLogo from '@/components/ProviderLogo';
import { modelIdentity } from '@/lib/providers';
import { defaultCapabilitiesForAdapter, type ModelCapabilities, type ModelWrite, type ProviderAdapter, type ProviderCatalogModel, type VendorModel } from '../api';

type CapabilityKey = Exclude<keyof ModelCapabilities, 'catalog' | 'video_schema'>;

const capabilityChoices: Array<{ key: CapabilityKey; label: string; help: string }> = [
  { key: 'supports_tool_calls', label: 'Function tools', help: 'Tool call responses' },
  { key: 'supports_streaming_tool_calls', label: 'Streaming tools', help: 'Tool deltas in streams' },
  { key: 'supports_structured_output', label: 'Structured output', help: 'JSON schema response format' },
  { key: 'supports_embeddings', label: 'Embeddings', help: 'Text embedding requests' },
  { key: 'supports_embedding_dimensions', label: 'Embedding dimensions', help: 'Custom vector size' },
  { key: 'supports_embedding_base64', label: 'Base64 embeddings', help: 'Base64 vector encoding' },
  { key: 'supports_responses', label: 'Responses API', help: 'OpenAI Responses API' },
  { key: 'supports_messages', label: 'Messages API', help: 'Anthropic Messages requests' },
  { key: 'supports_messages_streaming', label: 'Messages streaming', help: 'Streaming Messages responses' },
  { key: 'supports_messages_tools', label: 'Messages tools', help: 'Tool use on Messages' },
  { key: 'supports_messages_streaming_tools', label: 'Messages streaming tools', help: 'Streaming tool deltas on Messages' },
  { key: 'supports_generate_content', label: 'Gemini API', help: 'Google Gemini GenerateContent requests' },
  { key: 'supports_generate_content_streaming', label: 'Gemini streaming', help: 'Streaming GenerateContent responses' },
];

function choiceVisible(key: CapabilityKey, adapter?: ProviderAdapter) {
  if (!adapter) return true;
  if (key.startsWith('supports_messages')) return adapter === 'openrouter' || adapter === 'anthropic' || adapter === 'openai';
  if (key.startsWith('supports_generate_content')) return adapter === 'gemini';
  if (key === 'supports_responses' || key.startsWith('supports_embedding')) {
    return adapter === 'openrouter' || adapter === 'openai' || adapter === 'ark';
  }
  return adapter === 'openrouter' || adapter === 'openai' || adapter === 'ark' || adapter === 'gemini';
}

export type NativeProtocolCheckOutcome = {
  verified: boolean;
  streaming_verified?: boolean;
  http_status: number | null;
  has_native_structure: boolean;
  has_usage: boolean;
  settlement_status: 'settled' | 'reconciliation_required' | 'released_not_executed';
  reserved_bound_nanos: number;
  actual_cost_nanos: number | null;
  detail: string | null;
};

export type NativeProtocolQualificationResponse = {
  job_id: string;
  replayed: boolean;
  currency: string;
  probe_payer: 'platform' | 'owner_account';
  probe_budget_cap_nanos: number;
  reserved_bound_nanos: number;
  actual_cost_nanos: number | null;
  has_uncertain_expense: boolean;
  applied: boolean;
  model_revision: number;
  results: {
    messages?: NativeProtocolCheckOutcome;
    responses?: NativeProtocolCheckOutcome;
  };
  capabilities: Partial<ModelCapabilities>;
};

export default function ModelMappingForm({ apiBase, callableId, renameDraft, impactToken, activeOffer, connectionField, ownerFunded = false, accessScope, adapter, initialAlias = "", model, catalog, catalogLoading, catalogError, disabled: parentDisabled, withinModal = false, onSubViewChange, onCancel, onSave, onRetryCatalog, onQualifyProtocols, onReviewAccess }: {
  apiBase?: string;
  callableId?: string;
  renameDraft?: string;
  impactToken?: string;
  activeOffer?: boolean;
  connectionField?: ReactNode;
  ownerFunded?: boolean;
  accessScope?: 'commercial' | 'personal' | 'internal';
  adapter?: ProviderAdapter;
  initialAlias?: string;
  model: VendorModel | null;
  catalog: ProviderCatalogModel[];
  catalogLoading: boolean;
  catalogError: string;
  disabled: boolean;
  withinModal?: boolean;
  onSubViewChange?: (active: boolean) => void;
  onCancel: () => void;
  onRetryCatalog?: () => void;
  onReviewAccess?: () => void;
  onQualifyProtocols?: (limit:ProbeLimit) => Promise<NativeProtocolQualificationResponse>;
  onSave: (input: ModelWrite, nameOnly?: boolean) => Promise<void>;
}) {
  const { t: uiT, format: uiF } = useUILocale();
  const personal = accessScope === 'personal'
    || (accessScope === undefined && (ownerFunded || model?.owner_funded === true));
  const internalShared = accessScope === 'internal';
  const [customAlias, setCustomAlias] = useState(Boolean(initialAlias));
  function suggestAlias(id: string) {
    if (!model && !customAlias) setAlias(id.replace(/[^A-Za-z0-9._/-]+/g, '-').replace(/-+/g, '-').replace(/^-|-$/g, '').slice(0, 200));
  }
  const [confirmedTarget, setConfirmedTarget] = useState('');
  const [alias, setAlias] = useState(model?.alias ?? initialAlias);
  const [upstreamModel, setUpstreamModel] = useState(model?.upstream_model ?? '');
  const [publicCatalog, setPublicCatalog] = useState(model?.public_catalog ?? internalShared);
  const [stopConfirmed,setStopConfirmed]=useState(false);
  const [enabled, setEnabled] = useState(model?.enabled ?? true);
  const [capabilities, setCapabilities] = useState<ModelCapabilities>(() =>
    model?.capabilities ?? defaultCapabilitiesForAdapter(adapter),
  );
  const originalCatalog = useRef(model?.capabilities.catalog);
  const [catalogQuery, setCatalogQuery] = useState('');
  const [catalogOpen, setCatalogOpen] = useState(false);
  const catalogSearch = useRef<HTMLInputElement>(null);
  const videoTriggerRef = useRef<HTMLButtonElement>(null);
  const [videoEditing, setVideoEditing] = useState(false);
  const wasVideoEditing = useRef(false);
  useEffect(() => {
    onSubViewChange?.(withinModal && videoEditing);
    if (wasVideoEditing.current && !videoEditing && withinModal) {
      requestAnimationFrame(() => videoTriggerRef.current?.focus());
    }
    wasVideoEditing.current = videoEditing;
  }, [onSubViewChange, videoEditing, withinModal]);

  const [saveError, setSaveError] = useState('');
  const { budgetFields, probeCurrency, capNanos, reviewFirst, reviewNotice } = useProbeBudget(apiBase);
  const [qualifyingProtocols, setQualifyingProtocols] = useState(false);
  const disabled = parentDisabled || qualifyingProtocols;
  const [protocolResult, setProtocolResult] = useState<NativeProtocolQualificationResponse | null>(null);
  const [protocolError, setProtocolError] = useState('');
  const [protocolReviewExpired, setProtocolReviewExpired] = useState(false);
  const visibleCatalog = catalog
    .filter(item => !catalogQuery || `${item.name} ${item.id}`.toLowerCase().includes(catalogQuery.toLowerCase()))
    .slice(0, 12);

  useEffect(() => {
    originalCatalog.current = model?.capabilities.catalog;
    setAlias(model?.alias ?? initialAlias);
    setConfirmedTarget('');
    setUpstreamModel(model?.upstream_model ?? '');
    setPublicCatalog(model?.public_catalog ?? internalShared);
    setEnabled(model?.enabled ?? true);
    // Adding absent capability flags changes qualification even on a route-only edit.
    const current = model?.capabilities ?? defaultCapabilitiesForAdapter(adapter);
    setCapabilities(renameDraft === undefined ? current : {
      ...current, catalog: { ...current.catalog, name: renameDraft || null },
    });
    setCatalogQuery('');
    setCatalogOpen(false);
    setProtocolResult(current => current?.model_revision === model?.revision ? current : null);
    setProtocolError('');
    setProtocolReviewExpired(false);
  }, [model?.alias, model?.revision, internalShared, adapter, renameDraft]);

  async function runProtocolQualification() {
    if (!onQualifyProtocols || disabled || !unchanged || reviewFirst || protocolReviewExpired) return;
    setSaveError('');
    setQualifyingProtocols(true);
    setProtocolError('');
    try {
      const outcome = await onQualifyProtocols({probeCurrency,capNanos});
      setProtocolResult(outcome);
    } catch (err) {
      if (err instanceof ApiRequestError && err.errorType === 'protocol_apply_conflict') setProtocolReviewExpired(true);
      setProtocolError(formatUserFacingError(err, uiT('Native protocol verification failed.', '原生协议实测失败。')));
    } finally {
      setQualifyingProtocols(false);
    }
  }

  function chooseTarget(id: string, item?: ProviderCatalogModel) {
    if (model && upstreamModel === model.upstream_model) originalCatalog.current = capabilities.catalog;
    const catalogEntry = model && id === model.upstream_model ? originalCatalog.current : item?.catalog;
    setConfirmedTarget('');
    setUpstreamModel(id);
    setCapabilities(current => {
      const next = model ? { ...current } : defaultCapabilitiesForAdapter(adapter, id, catalogEntry);
      if (catalogEntry !== undefined) next.catalog = catalogEntry;
      else delete next.catalog;
      return next;
    });
    suggestAlias(id);
    setCatalogQuery(item?.name ?? id);
    setCatalogOpen(false);
  }

  function updateCapability(key: CapabilityKey, checked: boolean) {
    setCapabilities(previous => {
      const next = { ...previous, [key]: checked };
      if (key === 'supports_tool_calls' && !checked) next.supports_streaming_tool_calls = false;
      if (key === 'supports_streaming_tool_calls' && checked) {
        next.supports_tool_calls = true;
        if (adapter === 'gemini') {
          next.supports_generate_content = true;
          next.supports_generate_content_streaming = true;
        }
      }
      if (key === 'supports_structured_output' && checked && adapter === 'gemini') {
        next.supports_generate_content = true;
      }
      if (key === 'supports_embeddings' && !checked) {
        next.supports_embedding_dimensions = false;
        next.supports_embedding_base64 = false;
      }
      if ((key === 'supports_embedding_dimensions' || key === 'supports_embedding_base64') && checked) {
        next.supports_embeddings = true;
      }
      if (key === 'supports_messages' && !checked) {
        next.supports_messages_streaming = false;
        next.supports_messages_tools = false;
        next.supports_messages_streaming_tools = false;
      }
      if (key === 'supports_messages_streaming') {
        if (checked) next.supports_messages = true;
        else next.supports_messages_streaming_tools = false;
      }
      if (key === 'supports_messages_tools') {
        if (checked) next.supports_messages = true;
        else next.supports_messages_streaming_tools = false;
      }
      if (key === 'supports_messages_streaming_tools' && checked) {
        next.supports_messages = true;
        next.supports_messages_streaming = true;
        next.supports_messages_tools = true;
      }
      if (key === 'supports_generate_content' && !checked) {
        next.supports_generate_content_streaming = false;
        if (adapter === 'gemini') {
          next.supports_tool_calls = false;
          next.supports_streaming_tool_calls = false;
          next.supports_structured_output = false;
        }
      }
      if (key === 'supports_generate_content_streaming') {
        if (checked) next.supports_generate_content = true;
        else if (adapter === 'gemini') next.supports_streaming_tool_calls = false;
      }
      return next;
    });
  }

  function canonicalJson(value: unknown): string {
    if (Array.isArray(value)) return `[${value.map(canonicalJson).join(',')}]`;
    if (value && typeof value === 'object') {
      const entries = Object.entries(value as Record<string, unknown>)
        .filter(([, v]) => v !== undefined)
        .sort(([a], [b]) => a.localeCompare(b));
      return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${canonicalJson(v)}`).join(',')}}`;
    }
    return JSON.stringify(value);
  }
  const changingTarget = !!model && upstreamModel.trim() !== model.upstream_model;
  const capabilitiesChanged = !!model && canonicalJson(capabilities) !== canonicalJson(model.capabilities);
  const unchanged = !!model && !changingTarget && !capabilitiesChanged && alias.trim() === model.alias &&
    publicCatalog === model.public_catalog && enabled === model.enabled;
  function withoutName(value: ModelCapabilities) {
    const {catalog, ...rest} = value;
    const {name: _name, name_pinned: _pin, ...metadata} = catalog ?? {};
    return JSON.stringify([rest, metadata]);
  }
  const nameOnly = model && !changingTarget && enabled === model.enabled && publicCatalog === model.public_catalog &&
    capabilities.catalog?.name !== model.capabilities.catalog?.name &&
    withoutName(capabilities) === withoutName(model.capabilities);
  const priceAtRisk = model && activeOffer && enabled && !nameOnly && (changingTarget || capabilitiesChanged);
  const targetNeedsReview = changingTarget && confirmedTarget !== upstreamModel.trim();
  const stopping = Boolean(model?.enabled && !enabled);
  const [impact,setImpact]=useState<ReturnType<typeof alternateSources>|null>(null);
  useEffect(()=>{
    setImpact(null);
    setStopConfirmed(false);
    if(!stopping||!model||personal||!impactToken) return;
    const controller=new AbortController();
    inventory(impactToken,false,controller.signal)
      .then(rows=>{if(!controller.signal.aborted)setImpact(alternateSources(rows,model))})
      .catch(()=>{if(!controller.signal.aborted)setImpact({names:[],incomplete:true})});
    return ()=>controller.abort();
  },[stopping,model,personal,impactToken]);
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (unchanged || targetNeedsReview || (stopping&&!stopConfirmed) || disabled || !alias.trim() || !upstreamModel.trim()) return;
    if (model && capabilities.catalog?.name && !capabilities.catalog.name.trim()) {
      setSaveError(uiT('Enter a name or clear the field to use the model ID.', '请输入显示名称，或清空后使用模型 ID。'));
      return;
    }
    setSaveError('');
    await onSave({
      alias: alias.trim(),
      upstream_model: upstreamModel.trim(),
      public_catalog: personal ? false : publicCatalog,
      enabled,
      capabilities: capabilities.video_schema ? { ...capabilities, video_schema: { ...capabilities.video_schema, ...(capabilities.video_schema.model_alias !== alias.trim() || capabilities.video_schema.upstream_model !== upstreamModel.trim() ? {revision:crypto.randomUUID()} : {}), model_alias: alias.trim(), upstream_model: upstreamModel.trim() } } : capabilities,
      ...(model ? {} : { pricing: null }),
      expected_revision: model?.revision ?? null,
    }, !!nameOnly);
  }

  const outputs = capabilities.catalog?.output_modalities;
  const showVideoSettings = Boolean(capabilities.video_schema || outputs?.includes('video'));

  return <><form hidden={withinModal && videoEditing} className={withinModal && videoEditing ? "hidden" : "flex min-h-0 flex-col gap-4"} onSubmit={event => void submit(event).catch(reason => setSaveError(formatUserFacingError(reason, 'Unable to save this model route.')))}>
    <div className="grid min-h-0 gap-4 overflow-y-auto overscroll-contain px-1 py-1">
    {saveError && <p role="alert" className="error-text">{uiT(saveError)}</p>}
    {renameDraft !== undefined && model && (
      <p className="text-sm" role="status">
        {uiT('This model changed. Your draft is here. Review the latest name before saving again.',
          '模型资料已更新，已保留你输入的名称。请核对当前名称后再保存。')}
        {' '}{uiT('Current name', '当前名称')} · <span className="break-all">{model.capabilities.catalog?.name || model.upstream_model}</span>
      </p>
    )}
    {connectionField}
    <div className={model ? "grid" : "model-form-fields"}>
      <div className="min-w-0 space-y-2">
        <Label htmlFor="model-upstream">{uiT("Upstream model")}</Label>
        <DropdownMenu open={catalogOpen} onOpenChange={open => {
          setCatalogOpen(open);
          if (open) {
            setCatalogQuery('');
            if (!catalog.length && !catalogLoading && !catalogError) onRetryCatalog?.();
          }
        }}>
          <DropdownMenuTrigger asChild>
            <Button id="model-upstream" type="button" variant="outline" disabled={disabled} className="w-full min-w-0 justify-between font-normal">
              <span className="truncate">{upstreamModel || uiT("Choose model or enter an ID")}</span><ChevronDown size={16} className="shrink-0" aria-hidden="true" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent onFocusCapture={event => { if (event.target === event.currentTarget) catalogSearch.current?.focus(); }} align="start" collisionPadding={12} className="w-[max(300px,var(--radix-dropdown-menu-trigger-width))] max-w-[calc(100vw-24px)]">
            <div className="p-1" onKeyDown={event => { if (!['Escape', 'Tab', 'ArrowDown', 'ArrowUp'].includes(event.key)) event.stopPropagation(); }}>
              <Input ref={catalogSearch} aria-label={uiT("Search provider models")} autoFocus maxLength={200} value={catalogQuery} onChange={event => setCatalogQuery(event.target.value)} onKeyDown={event => {
                if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                  event.preventDefault();
                  const items = event.currentTarget.closest('[role="menu"]')?.querySelectorAll<HTMLElement>('[role="menuitemradio"], [role="menuitem"]');
                  if (items?.length) items[event.key === 'ArrowDown' ? 0 : items.length - 1].focus();
                }
              }} placeholder={catalogLoading ? uiT("Loading provider models…") : uiT("Search models or enter an ID")} />
            </div>
            <DropdownMenuRadioGroup className="max-h-64 overflow-y-auto" value={upstreamModel} onValueChange={id => { const item = catalog.find(item => item.id === id); if (item) chooseTarget(id, item); }}>
              {visibleCatalog.map(item => <DropdownMenuRadioItem key={item.id} value={item.id}>
                <ProviderLogo provider={modelIdentity({ id: item.id, catalog: item.catalog ?? { name: item.name } })} size="small" />
                <span className="min-w-0"><strong className="block truncate">{item.name}</strong><small className="block truncate text-muted-foreground">{item.id}</small></span>
              </DropdownMenuRadioItem>)}
            </DropdownMenuRadioGroup>
            {catalogQuery.trim() && !catalog.some(item => item.id === catalogQuery.trim()) && <>
              <DropdownMenuSeparator />
              <DropdownMenuItem onSelect={() => {
                chooseTarget(catalogQuery.trim());
              }}><span className="min-w-0 truncate">{uiT("Use model ID “")}{catalogQuery.trim()}”</span></DropdownMenuItem>
            </>}
            {visibleCatalog.length === 0 && <div role="status" className="flex items-center gap-1.5 p-2 text-sm text-muted-foreground">{catalogLoading ? <><Loader2 size={14} className="animate-spin" aria-hidden="true" /><span>{uiT("Loading provider models…")}</span></> : catalogError ? uiT("Catalog unavailable. Enter a model ID above.") : uiT("No matching models. You can enter a model ID above.")}</div>}
          </DropdownMenuContent>
        </DropdownMenu>
        {catalogError && <div className="grid justify-items-start gap-2 text-sm text-muted-foreground" role="status">{uiT("The Provider catalog could not be loaded:")}{" "}{uiT(catalogError)}{" "}{uiT("You can still enter an upstream model ID.")}{onRetryCatalog && <Button type="button" variant="outline" size="sm" disabled={disabled || catalogLoading} onClick={onRetryCatalog}>{uiT("Retry model catalog")}</Button>}</div>}
      </div>
      {!model && <div className="min-w-0 space-y-2">
        <Label htmlFor="model-alias">{uiT("Route ID", "路由标识")}</Label>
        <Input id="model-alias" value={alias} onChange={event => { setCustomAlias(Boolean(event.target.value.trim())); setAlias(event.target.value); }} maxLength={200} placeholder={uiT("e.g. fast or team/model")} required disabled={disabled} />
      </div>}

    </div>
    {changingTarget && model && <div className="space-y-2 break-all border-l-2 border-amber-500 pl-3 text-sm">
      <p>{uiT('Current model', '当前型号')} · {model.upstream_model}</p>
      <p>{uiT('New model', '新型号')} · {upstreamModel}</p>
      <p>{uiT('Callers keep the same model ID. Check the new model’s cost and capabilities before using it. To keep both versions, add a separate model.', '调用方仍使用原模型 ID。请核对新型号的成本和能力。如需保留两个版本，请另行添加模型。')}</p>
      <Button variant="outline" size="sm" type="button" disabled={disabled} onClick={() => chooseTarget(model.upstream_model)}>
        {uiT('Keep original model', '保留原型号')}
      </Button>
      <Label><Checkbox checked={!targetNeedsReview} disabled={disabled} onCheckedChange={v => setConfirmedTarget(v === true ? upstreamModel.trim() : '')} />
        {uiT('Replace the model for this source', '确认更换此来源的实际型号')}
      </Label>
    </div>}
    {model && <div className="min-w-0 space-y-1.5">
      <Label htmlFor="model-display-name">{uiT('Catalog display name', '目录显示名称')}</Label>
      <Input id="model-display-name" disabled={disabled} maxLength={120} value={capabilities.catalog?.name ?? ''}
        placeholder={upstreamModel} onChange={event => {
          const name = event.target.value;
          setCapabilities(current => {
            if (!name && !model.capabilities.catalog?.name && !changingTarget) {
              const next = { ...current };
              if (model.capabilities.catalog) next.catalog = model.capabilities.catalog;
              else delete next.catalog;
              return next;
            }
            return { ...current, catalog: { ...current.catalog, name: name || null } };
          });
        }} />
      <p className="text-xs text-muted-foreground">{uiT('Keeps the model ID and price unchanged.', '不影响调用 ID 与价格。')}</p>
      <p className="break-all font-mono text-xs">{callableId || model.public_model_id || model.alias}</p>
    </div>}
    {priceAtRisk && <p role="alert" className="text-sm text-amber-800 dark:text-amber-300">
      {uiT('Changing the upstream model or its capabilities can pause this price until you review it.', '更换实际型号或修改模型能力可能暂停报价。核对并重新启用前，此来源可能无法接收新请求。')}
    </p>}
    <div className="model-route-switches">
      <Label className="model-switch"><Checkbox checked={enabled} disabled={disabled} onCheckedChange={value => {setEnabled(value === true);setStopConfirmed(false)}} /><span><strong>{uiT("Use this source", "启用此来源")}</strong><small>{uiT("Turn off to stop new calls through this key for this model.", "关闭后，此模型不再通过这把密钥接收新请求。")}</small></span></Label>
      {personal ? <p className="text-sm text-muted-foreground">{uiT("Private model. Available only to the account that owns this API key.")}</p> : <Label className="model-switch"><Checkbox checked={publicCatalog} disabled={disabled} onCheckedChange={value => setPublicCatalog(value === true)} /><span><strong>{uiT("Show in public catalog")}</strong><small>{uiT("Visitors can see the listing once priced. This does not grant workspace access.", "定价后访客可见。此选项不改变工作空间的调用权限。")}</small></span></Label>}
    </div>
    {model&&stopping&&<div className="space-y-2 rounded-lg border p-3 text-sm">
      <p className="break-all font-medium">{model.public_model_id||model.alias} · {model.upstream_model}</p>
      <p>{uiT('This route will stop accepting new requests. Without a verified alternative, callers will lose access. You can re-enable the route here.', '这条渠道将停止接受新请求。如果没有已验证的备用渠道，调用此模型的用户将无法继续使用。可在这里重新启用。')}</p>
      {impactToken&&!personal&&<div role="status" className="flex items-center gap-1.5 text-xs text-muted-foreground">{!impact ? <><Loader2 size={13} className="animate-spin" aria-hidden="true" /><span>{uiT('Checking other sources…','正在查询其他渠道…')}</span></> : <>
        {impact.names.length ? uiT('Other verified sources','其他已验证渠道') : uiT('No verified alternative found.','未找到已验证的备用渠道。')} {impact.names.join(' / ')}
        {impact.incomplete&&uiT(' Some sources could not be checked.',' 部分渠道未能核实。')}
      </>}</div>}
      <Label><Checkbox checked={stopConfirmed} disabled={disabled} onCheckedChange={v=>setStopConfirmed(v===true)}/>{uiT('Confirm stopping this route','确认停用这条渠道')}</Label>
    </div>}
    {model&&publicCatalog!==model.public_catalog&&!personal&&null}
    <details className="space-y-3"><summary className="cursor-pointer text-sm font-medium">{uiT("Advanced settings", "高级设置")}</summary>
    {capabilities.catalog && <div className="space-y-1 text-sm text-muted-foreground">
      <h3 className="font-medium text-foreground">{uiT("Model details", "模型详情")}</h3>
      {capabilities.catalog.name && <p>{capabilities.catalog.name}</p>}
      <p>{uiT("Context:")}{" "}{capabilities.catalog.context_length?.toLocaleString(readUILocale()) ?? uiT("Not reported")}{" "}{uiT("· Maximum output:")}{" "}{capabilities.catalog.max_completion_tokens?.toLocaleString(readUILocale()) ?? uiT("Not reported")}</p>
      <p>{uiT("Inputs:")}{" "}{capabilities.catalog.input_modalities?.join(', ') || uiT("Not reported")}{" "}{uiT("· Outputs:")}{" "}{capabilities.catalog.output_modalities?.join(', ') || uiT("Not reported")}</p>
      {model && JSON.stringify(model.capabilities.catalog) !== JSON.stringify(capabilities.catalog) && <p>{personal || internalShared ? uiT("This replaces the saved catalog metadata for this route.") : uiT("This replaces the saved catalog metadata for this route. Existing purchase rates and customer prices are preserved.")}</p>}
    </div>}
    {showVideoSettings && <div className="grid gap-2">
      <div className="flex flex-wrap items-center justify-between gap-3"><div><h3 className="text-sm font-semibold">{uiT("Video configuration")}</h3><p className="text-sm text-muted-foreground">{capabilities.video_schema ? uiF("Configured · {0}", [capabilities.video_schema.channel]) : uiT("No video schema configured")}</p></div><Button ref={videoTriggerRef} type="button" variant="outline" disabled={disabled || !alias.trim() || !upstreamModel.trim()} onClick={() => setVideoEditing(true)}>{capabilities.video_schema ? uiT("Edit video configuration") : uiT("Configure video")}</Button></div>
      {!ownerFunded && !internalShared && capabilities.video_schema && <p className="text-sm text-muted-foreground">{uiT("Changes can pause affected offers. Review the rates and enable them again after updating the connection.")}</p>}
    </div>}
    <fieldset className="model-capabilities" disabled={disabled}>
      <legend>{uiT("Model capabilities & overrides", "模型能力与覆盖开关")}</legend>
      <p>{uiT("Standard chat capabilities are enabled by default. Uncheck only to disable an unsupported feature.", "默认开启标准对话能力，仅在上游不支持时关闭。")}</p>
      {changingTarget && onQualifyProtocols && <p>{uiT("Save the new model before testing its protocols.", "请先保存新型号，再验证它支持的协议。")}</p>}
      {model && !changingTarget && onQualifyProtocols && (adapter === 'openai' || adapter === 'openrouter' || adapter === 'anthropic') && !capabilities.supports_embeddings && !capabilities.video_schema && (
        <div className="space-y-2 rounded-md border border-border/70 p-3">
          <p className="text-sm font-medium text-foreground">{uiT("Native protocol verification", "原生协议验证")}</p>
          {reviewFirst ? (
            <p className="text-xs text-muted-foreground">{reviewNotice}</p>
          ) : !unchanged ? (
            <p className="text-xs text-muted-foreground">{uiT('Save or undo your edits before verifying protocols.', '请先保存或撤销编辑，再验证协议。')}</p>
          ) : !protocolResult?.applied && (
            <>
              <p className="text-xs leading-relaxed">
                {uiT('Saving new protocols pauses this route until a separate paid access check succeeds. Prices stay the same.',
                  '保存新协议后，此渠道将暂停接收请求。需另行确认费用并通过访问验证才能恢复。报价不变。')}
              </p>
              <div className="flex flex-wrap items-center gap-2">
                {budgetFields(disabled, 'protocol')}
                <Button type="button" variant="outline" size="sm" disabled={disabled || protocolReviewExpired} onClick={() => void runProtocolQualification()}>
                  {qualifyingProtocols ? uiT('Verifying…', '验证中…') : uiT('Verify and save protocols', '验证并保存协议')}
                </Button>
              </div>
            </>
          )}
          {protocolError && <p role="alert" className="text-xs text-destructive">{protocolError}</p>}
          {protocolResult && (
            <div role="status" className="space-y-1 text-xs text-muted-foreground">
              {protocolResult.results.messages && (
                <p>
                  <strong className="text-foreground">{uiT("Messages API", "Messages 协议")}</strong> ·{' '}
                  {protocolResult.results.messages.verified
                    ? protocolResult.results.messages.streaming_verified
                      ? uiT("Verified (standard & streaming)", "已验证（支持常规与流式）")
                      : uiT("Verified (standard only)", "已验证（仅支持常规）")
                    : formatUserFacingError(protocolResult.results.messages.detail, uiT("Not verified", "未通过验证"))}
                </p>
              )}
              {protocolResult.results.responses && (
                <p>
                  <strong className="text-foreground">{uiT("Responses API", "Responses 协议")}</strong> ·{' '}
                  {protocolResult.results.responses.verified
                    ? uiT("Verified", "已验证")
                    : formatUserFacingError(protocolResult.results.responses.detail, uiT("Not verified", "未通过验证"))}
                </p>
              )}
              <p>
                {protocolResult.has_uncertain_expense || protocolResult.actual_cost_nanos == null
                  ? uiT('Final cost pending. Check usage before retrying.', '最终费用待核对，请先查看用量再决定是否重试。')
                  : <span className="inline-flex flex-wrap gap-x-2 tabular-nums">
                      <span>{uiT('Protocol check', '协议验证费用')} · {protocolResult.currency} {formatExactNanos(protocolResult.actual_cost_nanos)}</span>
                      <span>{uiT('Limit', '上限')} · {protocolResult.currency} {formatExactNanos(protocolResult.probe_budget_cap_nanos)}</span>
                    </span>}
              </p>
              {protocolResult.applied && (
                <>
                  <p className="text-foreground">{uiT('Protocols saved. Prices unchanged. Verify access separately to resume traffic.', '协议已保存，报价不变。重新验证访问权限后，此渠道可恢复接收请求。')}</p>
                  {onReviewAccess && unchanged && (
                    <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={onReviewAccess}>
                      {uiT('Review access check', '核对访问验证费用')}
                    </Button>
                  )}
                </>
              )}
            </div>
          )}
        </div>
      )}
      <div className="model-capability-grid">
        {capabilityChoices.filter(choice => choiceVisible(choice.key, adapter)).map(choice => {
          const dependent = (choice.key === 'supports_streaming_tool_calls' && (!capabilities.supports_tool_calls || (adapter === 'gemini' && !capabilities.supports_generate_content_streaming)))
            || ((choice.key === 'supports_tool_calls' || choice.key === 'supports_structured_output') && adapter === 'gemini' && !capabilities.supports_generate_content)
            || ((choice.key === 'supports_embedding_dimensions' || choice.key === 'supports_embedding_base64') && !capabilities.supports_embeddings)
            || ((choice.key === 'supports_messages_streaming' || choice.key === 'supports_messages_tools') && !capabilities.supports_messages)
            || (choice.key === 'supports_messages_streaming_tools' && !(capabilities.supports_messages && capabilities.supports_messages_streaming && capabilities.supports_messages_tools))
            || (choice.key === 'supports_generate_content_streaming' && !capabilities.supports_generate_content);
          return <Label className={'model-capability' + (dependent ? ' is-dependent' : '')} key={choice.key}>
            <Checkbox checked={capabilities[choice.key]} disabled={disabled || dependent} onCheckedChange={value => updateCapability(choice.key, value === true)} />
            <span><strong>{uiT(choice.label)}</strong><small>{uiT(choice.help)}</small></span>
          </Label>;
        })}
      </div>
    </fieldset>
    </details>
    </div>
    <DialogFooter className="shrink-0">
        <Button type="button" variant="outline" disabled={disabled} onClick={onCancel}>{protocolResult?.applied && unchanged ? uiT("Done", "完成") : uiT("Cancel")}</Button>
        <Button type="submit" disabled={disabled || unchanged || targetNeedsReview || (stopping&&!stopConfirmed) || !alias.trim() || !upstreamModel.trim()}>{parentDisabled ? uiT("Saving…") : changingTarget ? uiT("Change upstream model", "更换实际型号") : nameOnly ? uiT("Save name", "保存名称") : priceAtRisk ? uiT("Save and review pricing", "保存并核对报价") : model ? uiT("Save changes") : uiT("Add model")}</Button>
    </DialogFooter>
  </form>
  {videoEditing && <VideoSchemaEditor inline={withinModal} modelAlias={alias.trim()} upstreamModel={upstreamModel.trim()} schema={capabilities.video_schema} onClose={() => setVideoEditing(false)} onApply={schema => { setCapabilities(current => { const next = {...current}; if (schema) next.video_schema = schema; else delete next.video_schema; return next; }); setVideoEditing(false); }} />}
  </>;
}
