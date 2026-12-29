import { useParams, type LoaderFunctionArgs } from 'react-router';
import { loadCriticalRouteEndpoint, routeShouldRevalidate, useOptionalRouteLoaderData } from '@/lib/route-data';
import ConnectGate from '@/shell/ConnectGate';
import { useDashboardContext } from '@/shell/dashboard-context';
import type { RouteHandle } from '@/shell/router-context';
import { workspaceKeyDetailPath, type WorkspaceKeyLookup } from './api';
import KeyDetailView from './components/KeyDetailView';

export const handle: RouteHandle = {
  destination: 'Workspace',
  navTo: 'keys',
  title: { en: 'Key', zh: '密钥' },
};

export function clientLoader(args: LoaderFunctionArgs) {
  return loadCriticalRouteEndpoint(args, ({ workspace, params }) => ({
    endpoint: workspace ? workspaceKeyDetailPath(workspace.id, params.keyId ?? '') : null,
  }));
}

export const shouldRevalidate = routeShouldRevalidate;

export default function KeyDetailRoute() {
  const { keyId = '' } = useParams();
  const loaderSnapshot = useOptionalRouteLoaderData<WorkspaceKeyLookup>();
  const { workspace } = useDashboardContext();
  const endpoint = workspace ? workspaceKeyDetailPath(workspace.id, keyId) : null;
  return <ConnectGate>
    {({ token, models, session }) => <KeyDetailView
      key={`${token}:${workspace?.id ?? ''}:${keyId}`}
      token={token}
      models={models}
      canWrite={session?.permissions.write === true}
      canConfigureSpending={session?.kind === 'installation' || session?.operator?.role === 'owner'}
      initialScope={workspace ? { organizationId: workspace.organization_id, projectId: workspace.id } : null}
      initialData={loaderSnapshot?.status === 'ready' && loaderSnapshot.endpoint === endpoint && loaderSnapshot.workspaceId === (workspace?.id ?? null) ? loaderSnapshot.data : undefined}
    />}
  </ConnectGate>;
}
