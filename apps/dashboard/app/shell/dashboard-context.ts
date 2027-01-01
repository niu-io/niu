import { useOutletContext } from 'react-router';
import type { FormEvent } from 'react';

export type CatalogMetadata = { readonly name_pinned?: boolean; name?: string | null; description?: string | null; context_length?: number | null; max_completion_tokens?: number | null; input_modalities?: string[]; output_modalities?: string[]; supported_parameters?: string[] };
export type CustomerTokenRates = {
  prompt_rate: string;
  completion_rate: string;
  cached_prompt_rate?: string | null;
  cache_write_prompt_rate?: string | null;
  reasoning_completion_rate?: string | null;
  cached_prompt_rate_source?: 'explicit' | 'inherits_prompt';
  cache_write_prompt_rate_source?: 'explicit' | 'inherits_prompt';
  reasoning_completion_rate_source?: 'explicit' | 'inherits_completion';
};
type CustomerTariff = CustomerTokenRates & { context_tiers?: (CustomerTokenRates & { minimum_input_tokens: string })[] };
export type CustomerPricing = CustomerTariff & {currency:string; unit:'nanounits_per_million_tokens'; request_fee_nanos?:string; minimum_charge_nanos?:string};
export type ModelMediaTariff = {
  channel: string; resolution: string; reference_video: boolean;
  unit_name: string; display_precision: number;
  price: { amount_atoms: string; per_quantity: { numerator: string; denominator: string }; meter: string };
};
export type CustomerUnitPricing = CustomerTariff & {definition_revision:string; unit_name:string; display_precision:number; atoms_per_unit:string; unit?:'atoms_per_million_tokens'; request_fee_atoms?:string; minimum_charge_atoms?:string; rounding_mode?:string; media_tariffs?: ModelMediaTariff[]};
export type ModelArchitecture = {
  modality?: string | null;
  input_modalities?: string[];
  output_modalities?: string[];
};
export type ModelCapabilities = {
  chat_completions?: boolean;
  streaming?: boolean;
  tool_calls?: boolean;
  supports_tool_calls?: boolean;
  structured_output?: boolean;
  supports_structured_output?: boolean;
  messages?: boolean;
  supports_messages?: boolean;
  responses?: boolean;
  supports_responses?: boolean;
  generate_content?: boolean;
  supports_generate_content?: boolean;
  generate_content_streaming?: boolean;
  supports_generate_content_streaming?: boolean;
  video?: boolean;
  reasoning?: boolean;
  embeddings?: boolean;
  supports_embeddings?: boolean;
  image_generation?: boolean;
  input_modalities?: string[];
  output_modalities?: string[];
};
export type Model = { max_output_tokens?: number | null; generation_capabilities?: {chat:boolean|null;image?:boolean|null;video:boolean|null}|null; architecture?: ModelArchitecture | null; capabilities?: ModelCapabilities | null; billing_source?: 'own_api_key' | 'niu_credits' | null; callable?: boolean; readiness_issues?: string[]; customer_pricing?: CustomerPricing | null; customer_unit_pricing?: CustomerUnitPricing | null; catalog?: CatalogMetadata; id: string; provider?: string; provider_name?: string | null; upstream_model?: string; public_catalog: boolean };
export type Health = { status: string; model_count?: number };
export type GatewayStatus = 'online' | 'offline' | 'checking';
export type Organization = { id: string; slug?: string; name: string; account_kind?: 'personal' | 'organization' };
export type MemberProfile = {name:string; email:string | null; avatar_data_url:string | null; revision:number};
export type Workspace = { id: string; slug?: string; route_slug?: string; slug_aliases?: string[]; is_default?: boolean; created_at_ms?: number; active_key_count?: number; requests_30d?: number; requests_by_day?: Array<{start_ms: number; request_count: number}>; last_request_at_ms?: number | null; deactivated_at?: string | null; deactivated_reason?: string | null; name: string; organization_id: string; organization_name: string };
export type SessionChatKey = {
  id: string;
  name: string;
  token: string;
  allowedModels: string[];
  organizationId: string;
  projectId: string;
};
export type WorkspaceProblem =
  | { kind: 'api'; endpoint: string; status: number }
  | { kind: 'missing'; workspace: string }
  | { kind: 'network' }
  | { kind: 'response' };
export type AccountRole = 'user' | 'admin';
export type AdminSession = {
  operating_mode?: 'internal' | 'resale';
  roles?: {available: AccountRole[]; active: AccountRole; switchable: boolean};
  admin_mode?: {available: boolean; enabled: boolean};
  profile?: MemberProfile | null;
  kind: 'installation' | 'operator';
  provider_memberships?: { id: string; slug?: string; name: string; role: 'manager' | 'viewer' }[];
  operator: null | {
    id: string;
    role: 'owner' | 'admin' | 'viewer';
    organization_id: string;
    project_id: string | null;
  };
  permissions: { read: boolean; write: boolean; manage_operators: boolean; platform_admin?: boolean; root_admin?: boolean };
};

/**
 * Platform administration is granted by installation tokens or explicit platform_admin
 * membership, independent of the member's customer workspace operator-management role.
 */
export function canManagePlatform(session: AdminSession | null | undefined): boolean {
  if (!session) return false;
  if (session.permissions?.platform_admin) return true;
  return session.kind === 'installation' && session.permissions?.manage_operators !== false;
}

/**
 * Administrator delegation (granting/revoking platform or root administrators) is
 * exclusive to active root administrators and installation credentials.
 */
export function canManageAdministrators(session: AdminSession | null | undefined): boolean {
  if (!session) return false;
  if (session.permissions?.root_admin) return true;
  return session.kind === 'installation' && session.permissions?.manage_operators !== false;
}

export type DashboardContext = {
  appearance?: {ready:boolean; saving:boolean; error:string; reload:()=>void};
  token: string;
  sessionChecked: boolean;
  session: AdminSession | null;
  roleSwitch?: {available: AccountRole[]; active: AccountRole; saving: boolean; error: string; setRole: (role: AccountRole) => Promise<boolean>};
  /** Publish a validated saved profile to the current authenticated session. */
  updateProfile?: (profile: MemberProfile) => void;
  providerDirectory?: {id: string; slug?: string; name: string}[];
  providerDirectoryLoading?: boolean;
  /** Set when the shared provider directory request failed; cached entries remain in providerDirectory. */
  providerDirectoryError?: string;
  reloadProviderDirectory?: () => void;
  organizations: Organization[];
  organization: Organization | null;
  selectOrganization: (organization: Organization) => void | Promise<void>;
  organizationSwitching?: boolean;
  organizationSwitchError?: string;
  createOrganization?: (name: string, slug?: string, initialWorkspaceName?: string, idempotencyKey?: string) => Promise<Organization>;
  renameOrganization?: (target: Organization, name: string) => Promise<Organization>;
  joinOrganization?: (inviteToken: string) => Promise<AdminSession>;
  /** Redeem a purpose-bound one-time invitation for the signed-in account. */
  acceptInvitation?: (invitationToken: string) => Promise<AdminSession>;
  openCreateOrganization?: () => void;
  workspaces: Workspace[];
  workspace: Workspace | null;
  workspaceLoading: boolean;
  reloadWorkspaces: () => void;
  workspaceError: WorkspaceProblem | null;
  selectWorkspace: (workspace: Workspace) => void;
  createWorkspace: (name: string, organizationId?: string, slug?: string, spendingLimit?: {currency: string; limit_nanos: string}) => Promise<Workspace>;
  /** Apply a rename confirmed by the workspace settings route action. */
  applyWorkspaceRename: (workspaceId: string, name: string) => void;
  deleteWorkspace: (workspace: Workspace) => Promise<void>;
  chatKeys: SessionChatKey[];
  rememberChatKey: (key: SessionChatKey) => void;
  forgetChatKey: (id: string) => void;
  draftToken: string;
  setDraftToken: (value: string) => void;
  models: Model[];
  modelsLoading?: boolean;
  modelsError?: string;
  health: Health | null;
  gatewayStatus: GatewayStatus;
  error: string;
  signOut: () => void;
  connect: (event: FormEvent<HTMLFormElement>) => Promise<void>;
  connectWithToken: (credential: string) => Promise<void>;
  refreshModels: (force?: boolean) => Promise<void>;
  refreshWorkspace: () => Promise<void>;
};

export function useDashboardContext() {
  return useOutletContext<DashboardContext>();
}
