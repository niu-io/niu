import { type ProbeLimit } from '@/features/providers/use-probe-budget';
import { useEffect, useRef, useState } from 'react';
import { IconChevronDown } from '@tabler/icons-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuRadioGroup, DropdownMenuRadioItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Label } from '@/components/ui/label';
import ModelMappingForm, { type NativeProtocolQualificationResponse } from '@/features/providers/components/ModelMappingForm';
import {
  request,
  type ModelWrite,
  type ProviderCatalogModel,
  type ProviderConnection,
  type ProviderModel,
} from '@/features/providers/api';
import { useLocale as useUILocale } from '@/shell/ui-locale';

export type ModelEditorTarget = {
  connectionId: string;
  model: ProviderModel | null;
  initialAlias?: string;
  activeOfferId?: string;
  callableId?: string;
  renameDraft?: string;
};

export function ProviderModelEditorDialog({
  token,
  canManage,
  busy,
  connections,
  editor,
  openerRef,
  inline = false,
  onChangeConnection,
  onClose,
  onSave,
  onProtocolsQualified,
}: {
  token: string;
  canManage: boolean;
  busy: boolean;
  connections: ProviderConnection[];
  editor: ModelEditorTarget | null;
  openerRef: React.RefObject<HTMLElement | null>;
  inline?: boolean;
  onChangeConnection: (connectionId: string) => void;
  onClose: () => void;
  onSave: (input: ModelWrite, nameOnly?: boolean) => Promise<void>;
  onProtocolsQualified?: () => void;
}) {
  const { t: uiT, format: uiF } = useUILocale();

  const [videoSubViewOpen, setVideoSubViewOpen] = useState(false);
  const [catalog, setCatalog] = useState<ProviderCatalogModel[]>([]);
  const [catalogError, setCatalogError] = useState('');
  const [catalogLoading, setCatalogLoading] = useState(false);
  const catalogRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    catalogRequest.current?.abort();
    setCatalog([]);
    setCatalogError('');
    setCatalogLoading(false);
    setVideoSubViewOpen(false);
    return () => catalogRequest.current?.abort();
  }, [editor?.connectionId, editor?.model?.alias]);

function makeRandomUuid(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = Array.from(bytes, b => b.toString(16).padStart(2, '0')).join('');
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  }
  throw new Error('Secure random generator unavailable.');
}

  const selectedConnection = connections.find(connection => connection.id === editor?.connectionId);

  async function qualifyProtocols({probeCurrency,capNanos}:ProbeLimit): Promise<NativeProtocolQualificationResponse> {
    if (!editor?.model || !selectedConnection) {
      throw new Error(uiT('Select a saved model first.', '请先选择一个已保存的模型。'));
    }
    const protocols = selectedConnection.adapter === 'anthropic' ? ['messages'] : ['messages', 'responses'];
    const idempotencyKey = makeRandomUuid();
    const result = await request<{ data: NativeProtocolQualificationResponse }>(
      token,
      `/api/v1/admin/providers/connections/${encodeURIComponent(selectedConnection.id)}/protocols`,
      'POST',
      {
        alias: editor.model.alias,
        protocols,
        apply_verified: true,
        expected_revision: editor.model.revision,
        probe_budget_authorized: true,
        probe_budget_currency: probeCurrency,
        probe_budget_cap_nanos: capNanos,
        idempotency_key: idempotencyKey,
      },
    );
    if (result.data.applied) {
      onProtocolsQualified?.();
    }
    return result.data;
  }

  async function loadCatalog() {
    if (!editor || !canManage || catalogLoading) return;
    const controller = new AbortController();
    catalogRequest.current?.abort();
    catalogRequest.current = controller;
    setCatalogLoading(true);
    setCatalogError('');
    try {
      const result = await request<{ data: ProviderCatalogModel[] }>(
        token,
        `/api/v1/admin/providers/connections/${encodeURIComponent(editor.connectionId)}/catalog`,
        'GET',
        undefined,
        controller.signal,
      );
      if (!controller.signal.aborted) {
        setCatalog(result.data);
      }
    } catch {
      if (!controller.signal.aborted) {
        setCatalogError('Catalog unavailable.');
      }
    } finally {
      if (!controller.signal.aborted) setCatalogLoading(false);
    }
  }

  if (inline) {
    if (!editor || !selectedConnection) return null;
    return (
      <div className="space-y-4">
        <div className={videoSubViewOpen ? 'sr-only' : 'space-y-1'}>
          <h3 className="text-base font-semibold">{editor.model ? uiF('Edit {0}', [editor.model.alias]) : uiT('Add model')}</h3>
          <p className="text-sm text-muted-foreground">{editor.model ? uiF('API key: {0}', [selectedConnection.name || uiT('Unnamed API key')]) : uiT('Choose a saved API key and upstream model.', '选择 API 密钥和上游模型。')}</p>
        </div>
        <ModelMappingForm renameDraft={editor.renameDraft} callableId={editor.callableId} apiBase={selectedConnection.api_base} impactToken={token} activeOffer={Boolean(editor.activeOfferId)}
          key={`${selectedConnection.id}:${editor.model?.alias ?? 'new'}`}
          connectionField={!editor.model && <div className="grid gap-2"><Label htmlFor="mapping-connection">{uiT('Provider API key')}</Label>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button id="mapping-connection" className="justify-between" variant="outline" disabled={busy}>
                    {selectedConnection.name || uiT('Unnamed API key')}
                    <IconChevronDown size={16} />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent>
                  <DropdownMenuRadioGroup value={selectedConnection.id} onValueChange={onChangeConnection}>
                    {connections.map(connection => (
                      <DropdownMenuRadioItem key={connection.id} value={connection.id}>
                        {connection.name || uiT('Unnamed API key')}
                        {!connection.enabled ? uiT('· Disabled') : ''}
                      </DropdownMenuRadioItem>
                    ))}
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
          </div>}
          withinModal
          onSubViewChange={setVideoSubViewOpen}
          initialAlias={editor.initialAlias}
          adapter={selectedConnection.adapter}
          ownerFunded={selectedConnection.owner_funded}
          accessScope={selectedConnection.access_scope}
          model={editor.model}
          catalog={catalog}
          catalogLoading={catalogLoading}
          catalogError={catalogError}
          onRetryCatalog={() => void loadCatalog()}
          onQualifyProtocols={editor.model && canManage ? qualifyProtocols : undefined}
          disabled={busy}
          onCancel={() => { setVideoSubViewOpen(false); onClose(); }}
          onSave={onSave}
        />
      </div>
    );
  }

  return (
    <Dialog open={!!editor} onOpenChange={open => { if (!open && !busy) { setVideoSubViewOpen(false); onClose(); } }}>
      <DialogContent
        onEscapeKeyDown={event => {
          const back = (event.currentTarget as HTMLElement).querySelector<HTMLButtonElement>('[data-dialog-back]');
          if (back) { event.preventDefault(); if (!back.disabled) back.click(); }
        }}
        onCloseAutoFocus={event => { event.preventDefault(); openerRef.current?.focus(); }}
        className={`max-h-[90dvh] min-w-0 sm:max-w-xl ${videoSubViewOpen ? 'overflow-y-auto' : 'flex flex-col overflow-hidden'}`}
      >
        <DialogHeader className={videoSubViewOpen ? 'sr-only' : undefined}>
          <DialogTitle>{editor?.model ? uiF('Edit {0}', [editor.model.alias]) : uiT('Add model')}</DialogTitle>
          <DialogDescription>{editor?.model ? uiF('API key: {0}', [selectedConnection?.name || uiT('Unnamed API key')]) : uiT('Choose a saved API key and upstream model.', '选择 API 密钥和上游模型。')}</DialogDescription>
        </DialogHeader>
        {editor && selectedConnection && (
            <ModelMappingForm renameDraft={editor.renameDraft} callableId={editor.callableId} apiBase={selectedConnection.api_base} impactToken={token} activeOffer={Boolean(editor.activeOfferId)}
              key={`${selectedConnection.id}:${editor.model?.alias ?? 'new'}`}
              connectionField={!editor.model && <div className="grid gap-2"><Label htmlFor="mapping-connection">{uiT('Provider API key')}</Label>
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button id="mapping-connection" className="justify-between" variant="outline" disabled={busy}>
                        {selectedConnection.name || uiT('Unnamed API key')}
                        <IconChevronDown size={16} />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent>
                      <DropdownMenuRadioGroup value={selectedConnection.id} onValueChange={onChangeConnection}>
                        {connections.map(connection => (
                          <DropdownMenuRadioItem key={connection.id} value={connection.id}>
                            {connection.name || uiT('Unnamed API key')}
                            {!connection.enabled ? uiT('· Disabled') : ''}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuContent>
                  </DropdownMenu>
              </div>}
              withinModal
              onSubViewChange={setVideoSubViewOpen}
              initialAlias={editor.initialAlias}
              adapter={selectedConnection.adapter}
              ownerFunded={selectedConnection.owner_funded}
              accessScope={selectedConnection.access_scope}
              model={editor.model}
              catalog={catalog}
              catalogLoading={catalogLoading}
              catalogError={catalogError}
              onRetryCatalog={() => void loadCatalog()}
              onQualifyProtocols={editor.model && canManage ? qualifyProtocols : undefined}
              disabled={busy}
              onCancel={() => { setVideoSubViewOpen(false); onClose(); }}
              onSave={onSave}
            />
        )}
      </DialogContent>
    </Dialog>
  );
}
