import type { Workspace } from './dashboard-context';
import { resolveWorkspacePathSegment } from './workspace-route';

export const EXPLICIT_WORKSPACE_STORAGE_KEY = 'niu.explicit-workspace';

export function readExplicitWorkspaceId(): string | null {
  try {
    const raw = window.localStorage.getItem(EXPLICIT_WORKSPACE_STORAGE_KEY);
    const trimmed = raw?.trim();
    return trimmed ? trimmed : null;
  } catch {
    return null;
  }
}

export function writeExplicitWorkspaceId(workspaceId: string): void {
  try {
    if (workspaceId.trim()) {
      window.localStorage.setItem(EXPLICIT_WORKSPACE_STORAGE_KEY, workspaceId.trim());
    }
  } catch {
    /* Storage is optional; URL remains authoritative. */
  }
}

export function clearExplicitWorkspaceId(): void {
  try {
    window.localStorage.removeItem(EXPLICIT_WORKSPACE_STORAGE_KEY);
  } catch {
    /* Storage is optional. */
  }
}

export type WorkspaceChoiceResolution = {
  workspace: Workspace | null;
  ambiguous: boolean;
  missingSegment: string | null;
};

/**
 * Resolve the paying workspace without conflating automatic first-item fallback
 * with an explicit user decision:
 * 1. An explicit segment always checks real accessible workspaces first (even if
 *    a real workspace has slug `"default"`).
 * 2. If an explicit non-alias workspace cannot be found / lost access, NEVER fall
 *    back to stored, operator, or first workspace.
 * 3. Without an explicit segment, prefer active/explicit stored selection or the
 *    sole accessible workspace; when multiple workspaces exist with no explicit
 *    selection, report `ambiguous: true` so the caller can ask the user.
 */
export function resolveWorkspaceChoice(params: {
  workspaces: Workspace[];
  requestedSegment?: string | null;
  activeWorkspace?: Workspace | null;
  explicitStoredId?: string | null;
  operatorProjectId?: string | null;
  selectedOrganizationId?: string | null;
}): WorkspaceChoiceResolution {
  const {
    workspaces,
    requestedSegment,
    activeWorkspace,
    explicitStoredId,
    operatorProjectId,
    selectedOrganizationId,
  } = params;

  const candidates = selectedOrganizationId
    ? workspaces.filter(item => item.organization_id === selectedOrganizationId)
    : workspaces;
  const trimmedSegment = requestedSegment?.trim() ?? '';

  if (trimmedSegment) {
    const direct =
      resolveWorkspacePathSegment(trimmedSegment, candidates) ??
      resolveWorkspacePathSegment(trimmedSegment, workspaces);
    if (direct) {
      return { workspace: direct, ambiguous: false, missingSegment: null };
    }
    if (trimmedSegment !== 'default') {
      return { workspace: null, ambiguous: false, missingSegment: trimmedSegment };
    }
  }

  if (candidates.length === 0) {
    return { workspace: null, ambiguous: false, missingSegment: null };
  }

  if (activeWorkspace && candidates.some(item => item.id === activeWorkspace.id)) {
    return {
      workspace: candidates.find(item => item.id === activeWorkspace.id) ?? null,
      ambiguous: false,
      missingSegment: null,
    };
  }

  if (explicitStoredId) {
    const explicit = candidates.find(item => item.id === explicitStoredId);
    if (explicit) {
      return { workspace: explicit, ambiguous: false, missingSegment: null };
    }
  }

  if (operatorProjectId) {
    const bound = candidates.find(item => item.id === operatorProjectId);
    if (bound) {
      return { workspace: bound, ambiguous: false, missingSegment: null };
    }
  }

  if (candidates.length === 1) {
    return { workspace: candidates[0], ambiguous: false, missingSegment: null };
  }

  return { workspace: null, ambiguous: true, missingSegment: null };
}
