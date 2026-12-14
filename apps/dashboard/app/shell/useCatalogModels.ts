import { authenticatedFetch as fetch } from '@/lib/authenticated-fetch';
import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from 'react';
import { fetchQuery, isAbortError, peekQuery } from '@/lib/query-cache';
import type { Model } from './dashboard-context';

const EMPTY_MODELS: Model[] = [];

export type CatalogModelsParams = {
  includeUncallable?: boolean;
  token: string;
  authorityKey: string;
  modelOrganizationId: string | undefined;
  modelWorkspaceId: string | undefined;
  connectionRevision: MutableRefObject<number>;
  connectionController: MutableRefObject<AbortController | null>;
  latestAuthorityRef: MutableRefObject<{ authorityKey: string }>;
};

export function useCatalogModels({
  includeUncallable = false,
  token,
  authorityKey,
  modelOrganizationId,
  modelWorkspaceId,
  connectionRevision,
  connectionController,
  latestAuthorityRef,
}: CatalogModelsParams) {
  const [rawModels, setModels] = useState<Model[]>([]);
  const [modelsCatalogState, setModelsCatalogState] = useState<
    'ready' | 'no_configured_sources' | 'discovery_pending' | 'no_grant' | 'no_visible_models' | undefined
  >(undefined);
  const [modelsLoadedFor, setModelsLoadedFor] = useState('');
  const [modelsLoading, setModelsLoading] = useState(true);
  const [modelsError, setModelsError] = useState('');
  const modelController = useRef<AbortController | null>(null);


  const modelsQueryPath = useMemo(() => {
    if (!modelOrganizationId) return '';
    return (
      '/api/v1/models?organization_id=' +
      encodeURIComponent(modelOrganizationId) +
      (modelWorkspaceId ? '&project_id=' + encodeURIComponent(modelWorkspaceId) : '') +
      (includeUncallable ? '&include_uncallable=true' : '')
    );
  }, [modelOrganizationId, modelWorkspaceId, includeUncallable]);

  // Never carry the admin diagnostic list into a workspace model picker.
  const catalogScope = JSON.stringify([authorityKey, modelsQueryPath]);
  const models = authorityKey && modelsLoadedFor === catalogScope ? rawModels : EMPTY_MODELS;

  const abortModels = useCallback(() => {
    modelController.current?.abort();
  }, []);

  const resetModels = useCallback((loading: boolean) => {
    modelController.current?.abort();
    setModels([]);
    setModelsCatalogState(undefined);
    setModelsLoadedFor('');
    setModelsError('');
    setModelsLoading(loading);
  }, []);

  const refreshModels = useCallback(
    async (force = false) => {
      if (!token || !authorityKey || !modelsQueryPath) return;
      const connection = connectionController.current;
      if (!connection || connection.signal.aborted) return;
      modelController.current?.abort();
      const controller = new AbortController();
      modelController.current = controller;
      const targetAuthority = authorityKey;
      const cachedPayload = peekQuery<{
        data: Model[];
        catalog_state?: 'ready' | 'no_configured_sources' | 'discovery_pending' | 'no_grant' | 'no_visible_models';
      }>(token, modelsQueryPath, { persist: true });
      const cached = cachedPayload?.data;
      if (Array.isArray(cached)) {
        setModels(cached);
        setModelsCatalogState(cachedPayload?.catalog_state);
        setModelsLoadedFor(catalogScope);
        setModelsLoading(false);
      } else {
        setModelsLoading(true);
      }
      setModelsError('');
      const revision = connectionRevision.current;
      try {
        const value = await fetchQuery<{
          data: Model[];
          catalog_state?: 'ready' | 'no_configured_sources' | 'discovery_pending' | 'no_grant' | 'no_visible_models';
        }>(
          token,
          modelsQueryPath,
          async signal => {
            const response = await fetch(modelsQueryPath, {
              headers: { authorization: `Bearer ${token}` },
              signal,
            });
            if (!response.ok) throw new Error('Could not load the model catalog.');
            const parsed = (await response.json()) as {
              data: Model[];
              catalog_state?: 'ready' | 'no_configured_sources' | 'discovery_pending' | 'no_grant' | 'no_visible_models';
            };
            if (!Array.isArray(parsed.data)) throw new Error('Invalid model catalog response.');
            return parsed;
          },
          {
            persist: true,
            force,
            awaitRevalidate: true,
            background: true,
            signal: AbortSignal.any([connection.signal, controller.signal]),
          },
        );
        if (
          revision === connectionRevision.current &&
          !controller.signal.aborted &&
          modelController.current === controller &&
          latestAuthorityRef.current.authorityKey === targetAuthority
        ) {
          setModels(value.data);
          setModelsCatalogState(value.catalog_state);
          setModelsLoadedFor(catalogScope);
        }
      } catch (reason) {
        if (
          !isAbortError(reason) &&
          revision === connectionRevision.current &&
          !controller.signal.aborted &&
          modelController.current === controller &&
          latestAuthorityRef.current.authorityKey === targetAuthority
        ) {
          setModelsError('Could not load the model catalog.');
        }
      } finally {
        if (
          revision === connectionRevision.current &&
          !controller.signal.aborted &&
          modelController.current === controller &&
          latestAuthorityRef.current.authorityKey === targetAuthority
        ) {
          setModelsLoading(false);
        }
      }
    },
    [token, authorityKey, catalogScope, modelsQueryPath, connectionController, connectionRevision, latestAuthorityRef],
  );

  useEffect(() => {
    setModelsError('');
    if (!token || !authorityKey || !modelsQueryPath) {
      setModels([]);
      setModelsLoadedFor('');
      setModelsLoading(Boolean(token));
      return;
    }
    const cached = peekQuery<{ data: Model[] }>(token, modelsQueryPath, { persist: true })?.data;
    if (Array.isArray(cached)) {
      setModels(cached);
      setModelsLoadedFor(catalogScope);
      setModelsLoading(false);
    } else {
      // Customer selling prices are workspace-specific; clear when switching to an uncached workspace scope.
      setModels([]);
      setModelsLoadedFor('');
      setModelsLoading(true);
    }
    void refreshModels(false);
    return () => modelController.current?.abort();
  }, [token, authorityKey, catalogScope, modelsQueryPath, refreshModels]);

  return {
    models,
    modelsCatalogState: authorityKey && modelsLoadedFor === catalogScope ? modelsCatalogState : undefined,
    modelsLoading,
    modelsError,
    refreshModels,
    resetModels,
    abortModels,
  };
}
