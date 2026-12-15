import {
  ALL_TOOLSET_GROUPS,
  DEFAULT_TOOLSETS,
  HOSTED_BASE_URL,
  type ToolsetGroup,
} from "./config.js";
import { callEvaluationTool, evaluationToolDefinitions } from "./evaluations.js";
import { callEventTool, eventToolDefinitions } from "./events.js";
import {
  augmentGenerationPayload,
  augmentKeySpendingLimits,
  augmentModelsPricing,
  formatCreditsPayload,
} from "./formatting.js";
import { callPoolTool, poolToolDefinitions } from "./pools.js";
import {
  assertProfileName,
  callProfileTool,
  listProfilesPayload,
  profileToolDefinitions,
} from "./profiles.js";
import {
  assertModelName,
  assertUuid,
  createChatCompletion,
  createEmbeddings,
  createImage,
  createMessage,
  createResponse,
  createSystemOne,
  createVideoJob,
  deleteVideoResults,
  estimateVideo,
  GatewayError,
  generateContent,
  getCredits,
  getGeneration,
  getVideoJob,
  getVideoJobBilling,
  getVideoJobObservations,
  getVideoJobResults,
  getVideoJobTimings,
  inspectKey,
  listCatalogModels,
  listGenerations,
  listMediaCapabilities,
  listModels,
  listVideoJobs,
  listVideoModels,
  refreshVideoJob,
  requestMediaEndpoint,
  retrieveVideoResult,
  waitForVideoJob,
  type GatewayClient,
  type GatewayMeta,
  type GatewayRequestOptions,
  type RoutingContext,
} from "./gateway.js";

export type ToolContentItem =
  | { type: "text"; text: string }
  | { type: "image"; data: string; mimeType: string };

export type ToolResult = { content: ToolContentItem[]; isError?: boolean };

const MAX_ARGUMENTS = 1_000_000;
const MAX_MULTIMODAL_ARGUMENTS = 20 * 1024 * 1024;
const MAX_INLINE_IMAGE_ARGUMENTS = MAX_MULTIMODAL_ARGUMENTS;
const PROTO_KEYS = new Set(["__proto__", "constructor", "prototype"]);

export async function callTool(
  client: GatewayClient,
  name: string,
  raw: unknown,
): Promise<ToolResult> {
  try {
    if (evaluationToolDefinitions.some(tool => tool.name === name)) {
      return text(JSON.stringify(await callEvaluationTool(client, name, raw)));
    }
    if (eventToolDefinitions.some(tool => tool.name === name)) {
      return text(JSON.stringify(await callEventTool(client, name, raw)));
    }
    if (poolToolDefinitions.some(tool => tool.name === name)) {
      return text(JSON.stringify(await callPoolTool(client, name, raw)));
    }
    if (profileToolDefinitions.some(tool => tool.name === name)) {
      return text(JSON.stringify(await callProfileTool(client, name, raw)));
    }
    switch (name) {
      case "connect_guide": {
        return text(JSON.stringify(await handleConnectGuide(client, raw)));
      }
      case "inspect_key": {
        rejectUnknownKeys(raw, [], "inspect_key");
        return text(JSON.stringify(await handleInspectKey(client)));
      }
      case "get_credits": {
        rejectUnknownKeys(raw, [], "get_credits");
        return text(JSON.stringify(formatCreditsPayload(await getCredits(client))));
      }
      case "list_models": {
        const filter = parseListModelsArgs(raw);
        const result = await listModels(client);
        return text(JSON.stringify(augmentModelsPricing(filterModelsResult(result, filter))));
      }
      case "list_catalog_models": {
        const filter = parseListCatalogModelsArgs(raw);
        const result = await listCatalogModels(client);
        return text(JSON.stringify(augmentModelsPricing(filterCatalogModelsResult(result, filter))));
      }
      case "get_generation": {
        const input = parseObjectArgs(raw, ["id"], "get_generation");
        const id = assertUuid(input.id, "generation attempt UUID");
        return text(JSON.stringify(augmentGenerationPayload(await getGeneration(client, id))));
      }
      case "list_recent_requests": {
        const input = parseObjectArgs(
          raw,
          ["limit", "after", "model", "status", "operation_id"],
          "list_recent_requests",
        );
        return text(
          JSON.stringify(
            augmentGenerationPayload(
              await listGenerations(client, {
                limit: input.limit === undefined ? undefined : Number(input.limit),
                after: optionalString(input.after, "after"),
                model: optionalString(input.model, "model"),
                status: optionalString(input.status, "status"),
                operation_id: optionalString(input.operation_id, "operation_id"),
              }),
            ),
          ),
        );
      }
      case "create_chat_completion": {
        const { body, options } = parseChatArgs(raw, "create_chat_completion");
        const { data, meta } = await createChatCompletion(client, body, options);
        return text(JSON.stringify(publicChat(data, meta)));
      }
      case "compare_models": {
        return text(JSON.stringify(await runCompareModels(client, raw)));
      }
      case "create_response": {
        const { body, options } = parseResponsesArgs(raw);
        const { data, meta } = await createResponse(client, body, options);
        return text(JSON.stringify(publicResponse(data, meta)));
      }
      case "create_message": {
        const { body, options } = parseMessagesArgs(raw);
        const { data, meta } = await createMessage(client, body, options);
        return text(JSON.stringify(attachMeta(data, meta)));
      }
      case "generate_content": {
        const { model, body, options } = parseGenerateContentArgs(raw);
        const { data, meta } = await generateContent(client, model, body, options);
        return text(JSON.stringify(attachMeta(data, meta)));
      }
      case "create_embeddings": {
        const { body, options } = parseEmbeddingsArgs(raw);
        const { data, meta } = await createEmbeddings(client, body, options);
        return text(JSON.stringify(attachMeta(data, meta)));
      }
      case "create_image": {
        return await handleCreateImage(client, raw);
      }
      case "create_systemone": {
        const { body, options } = parseSystemOneArgs(raw);
        const { data, meta } = await createSystemOne(client, body, options);
        return text(JSON.stringify(attachMeta(data, meta)));
      }
      case "list_video_models": {
        rejectUnknownKeys(raw, [], "list_video_models");
        return text(JSON.stringify(await listVideoModels(client)));
      }
      case "estimate_video": {
        const { body } = parseVideoGenerationArgs(raw, "estimate_video", false);
        return text(JSON.stringify(await estimateVideo(client, body)));
      }
      case "create_video_job": {
        const { body, options, wait, timeoutMs, intervalMs } = parseVideoGenerationArgs(
          raw,
          "create_video_job",
          true,
        );
        const { data, meta } = await createVideoJob(client, body, options);
        if (
          wait &&
          data !== null &&
          typeof data === "object" &&
          typeof (data as { id?: unknown }).id === "string"
        ) {
          const waited = await waitForVideoJob(client, (data as { id: string }).id, {
            timeoutMs,
            intervalMs,
          });
          return text(JSON.stringify(attachMeta(waited, meta)));
        }
        return text(JSON.stringify(attachMeta(data, meta)));
      }
      case "list_video_jobs": {
        const input = parseObjectArgs(raw, ["before", "limit"], "list_video_jobs");
        return text(
          JSON.stringify(
            await listVideoJobs(client, {
              before: input.before === undefined ? undefined : String(input.before),
              limit: input.limit === undefined ? undefined : Number(input.limit),
            }),
          ),
        );
      }
      case "get_video_job": {
        const input = parseObjectArgs(
          raw,
          ["id", "refresh", "include_billing", "include_timings", "include_results"],
          "get_video_job",
        );
        const id = assertUuid(input.id, "video job UUID");
        const refresh = optionalBoolean(input.refresh, "refresh") ?? false;
        const includeBilling = optionalBoolean(input.include_billing, "include_billing") ?? false;
        const includeTimings = optionalBoolean(input.include_timings, "include_timings") ?? false;
        const includeResults = optionalBoolean(input.include_results, "include_results") ?? false;
        const job = refresh ? await refreshVideoJob(client, id) : await getVideoJob(client, id);
        if (!includeBilling && !includeTimings && !includeResults) {
          return text(JSON.stringify(job));
        }
        const [billing, timings, results] = await Promise.all([
          includeBilling ? getVideoJobBilling(client, id) : Promise.resolve(undefined),
          includeTimings ? getVideoJobTimings(client, id) : Promise.resolve(undefined),
          includeResults ? getVideoJobResults(client, id) : Promise.resolve(undefined),
        ]);
        return text(
          JSON.stringify({
            job,
            ...(includeBilling ? { billing } : {}),
            ...(includeTimings ? { timings } : {}),
            ...(includeResults ? { results } : {}),
          }),
        );
      }
      case "refresh_video_job": {
        const input = parseObjectArgs(raw, ["id"], "refresh_video_job");
        const id = assertUuid(input.id, "video job UUID");
        return text(JSON.stringify(await refreshVideoJob(client, id)));
      }
      case "wait_for_video_job": {
        const input = parseObjectArgs(
          raw,
          ["id", "timeout_ms", "interval_ms"],
          "wait_for_video_job",
        );
        const id = assertUuid(input.id, "video job UUID");
        const timeoutMs =
          input.timeout_ms === undefined ? undefined : Number(input.timeout_ms);
        const intervalMs =
          input.interval_ms === undefined ? undefined : Number(input.interval_ms);
        return text(
          JSON.stringify(await waitForVideoJob(client, id, { timeoutMs, intervalMs })),
        );
      }
      case "get_video_job_billing": {
        const input = parseObjectArgs(raw, ["id"], "get_video_job_billing");
        const id = assertUuid(input.id, "video job UUID");
        return text(JSON.stringify(await getVideoJobBilling(client, id)));
      }
      case "get_video_job_diagnostics": {
        const input = parseObjectArgs(
          raw,
          ["id", "include_timings", "include_observations", "after", "limit"],
          "get_video_job_diagnostics",
        );
        const id = assertUuid(input.id, "video job UUID");
        const includeTimings = optionalBoolean(input.include_timings, "include_timings") ?? true;
        const includeObservations =
          optionalBoolean(input.include_observations, "include_observations") ?? true;
        const afterCursor = optionalString(input.after, "after");
        const [timings, observations] = await Promise.all([
          includeTimings ? getVideoJobTimings(client, id) : Promise.resolve(undefined),
          includeObservations
            ? getVideoJobObservations(client, id, {
                after: afterCursor,
                limit: input.limit === undefined ? undefined : Number(input.limit),
              })
            : Promise.resolve(undefined),
        ]);
        return text(
          JSON.stringify({
            id,
            ...(includeTimings ? { timings } : {}),
            ...(includeObservations ? { observations } : {}),
          }),
        );
      }
      case "get_video_job_results": {
        const input = parseObjectArgs(raw, ["id"], "get_video_job_results");
        const id = assertUuid(input.id, "video job UUID");
        return text(JSON.stringify(await getVideoJobResults(client, id)));
      }
      case "download_video_result": {
        return await handleDownloadVideoResult(client, raw);
      }
      case "delete_video_results": {
        const input = parseObjectArgs(raw, ["id"], "delete_video_results");
        const id = assertUuid(input.id, "video job UUID");
        return text(JSON.stringify(await deleteVideoResults(client, id)));
      }
      case "list_media_capabilities": {
        const input = parseObjectArgs(raw, ["model"], "list_media_capabilities");
        const model =
          input.model === undefined ? undefined : assertModelName(input.model, "model");
        return text(JSON.stringify(await listMediaCapabilities(client, model)));
      }
      case "media_asset_groups": {
        return text(JSON.stringify(await handleMediaAssetGroups(client, raw)));
      }
      case "media_assets": {
        return text(JSON.stringify(await handleMediaAssets(client, raw)));
      }
      case "media_asset_operations": {
        return text(JSON.stringify(await handleMediaAssetOperations(client, raw)));
      }
      case "media_verification_sessions": {
        return text(JSON.stringify(await handleMediaVerificationSessions(client, raw)));
      }
      case "media_image_ingestions": {
        return text(JSON.stringify(await handleMediaImageIngestions(client, raw)));
      }
      default:
        throw new Error(`Unknown tool: ${name}`);
    }
  } catch (error) {
    if (error instanceof GatewayError) {
      return { content: [{ type: "text", text: error.formatForTool() }], isError: true };
    }
    const message = error instanceof Error ? error.message : "Niu request failed";
    return { content: [{ type: "text", text: message }], isError: true };
  }
}

function text(value: string): ToolResult {
  return { content: [{ type: "text", text: value }] };
}

function attachMeta(value: unknown, meta: GatewayMeta): unknown {
  if (
    value === null ||
    typeof value !== "object" ||
    Array.isArray(value) ||
    (!meta.attempt_id && !meta.operation_id && !meta.request_id && !meta.pool_slug && !meta.pool_evidence)
  ) {
    return value;
  }
  return {
    ...(value as Record<string, unknown>),
    ...(meta.pool_slug ? { pool_slug: meta.pool_slug } : {}),
    ...(meta.pool_revision ? { pool_revision: meta.pool_revision } : {}),
    ...(meta.selected_model ? { selected_model: meta.selected_model } : {}),
    ...(meta.pool_evidence ? { pool_evidence: meta.pool_evidence } : {}),
    ...(meta.attempt_id ? { attempt_id: meta.attempt_id } : {}),
    ...(meta.operation_id ? { operation_id: meta.operation_id } : {}),
    ...(meta.request_id ? { request_id: meta.request_id } : {}),
  };
}

function enforceMaxArguments(raw: unknown, toolName: string, limit = MAX_ARGUMENTS): void {
  if (JSON.stringify(raw ?? {}).length > limit) {
    throw new Error(`${toolName} arguments exceed size limit`);
  }
}

function rejectUnknownKeys(
  raw: unknown,
  allowedKeys: readonly string[],
  toolName: string,
): Record<string, unknown> {
  if (raw === undefined || raw === null) return {};
  if (typeof raw !== "object" || Array.isArray(raw)) {
    if (allowedKeys.length === 0) {
      throw new Error(`${toolName} does not accept arguments`);
    }
    throw new Error(`${toolName} requires an object argument`);
  }
  const input = raw as Record<string, unknown>;
  if (allowedKeys.length === 0 && Object.keys(input).length > 0) {
    throw new Error(`${toolName} does not accept arguments`);
  }
  const allowed = new Set(allowedKeys);
  for (const key of Object.keys(input)) {
    if (!allowed.has(key)) {
      throw new Error(`${toolName} does not accept ${key}`);
    }
  }
  return input;
}

function parseObjectArgs(
  raw: unknown,
  allowedKeys: readonly string[],
  toolName: string,
  limit = MAX_ARGUMENTS,
): Record<string, unknown> {
  enforceMaxArguments(raw, toolName, limit);
  return rejectUnknownKeys(raw, allowedKeys, toolName);
}

function optionalBoolean(value: unknown, field: string): boolean | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== "boolean") throw new Error(`${field} must be a boolean`);
  return value;
}

function optionalString(value: unknown, field: string): string | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== "string" || value.trim() === "") {
    throw new Error(`${field} must be a non-empty string`);
  }
  return value;
}

const ROUTING_CONTEXT_TOKEN_PATTERN = /^[a-z0-9](?:[a-z0-9._-]*[a-z0-9])?$/;

function parseRoutingContext(value: unknown): RoutingContext | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error("routing_context must be an object with task and/or stage");
  }
  const input = rejectUnknownKeys(value, ["task", "stage"], "routing_context");
  const task = input.task;
  const stage = input.stage;
  if (task === undefined && stage === undefined) {
    throw new Error("routing_context requires task or stage");
  }
  for (const token of [task, stage]) {
    if (
      token !== undefined &&
      (typeof token !== "string" || token.length > 64 || !ROUTING_CONTEXT_TOKEN_PATTERN.test(token))
    ) {
      throw new Error("routing_context task and stage must be lowercase tokens up to 64 characters");
    }
  }
  return {
    ...(task === undefined ? {} : { task: task as string }),
    ...(stage === undefined ? {} : { stage: stage as string }),
  };
}

function parseListModelsArgs(raw: unknown): { search?: string; pricedOnly?: boolean } {
  const input = parseObjectArgs(raw, ["search", "priced_only"], "list_models");
  const search = optionalString(input.search, "search")?.toLowerCase();
  const pricedOnly = optionalBoolean(input.priced_only, "priced_only");
  return { search, pricedOnly };
}

function filterModelsResult(
  result: unknown,
  filter: { search?: string; pricedOnly?: boolean },
): unknown {
  if (!filter.search && !filter.pricedOnly) return result;
  if (result === null || typeof result !== "object" || Array.isArray(result)) return result;
  const record = result as { object?: unknown; data?: unknown };
  if (!Array.isArray(record.data)) return result;
  const filtered = record.data.filter((item) => {
    if (item === null || typeof item !== "object") return false;
    const model = item as { id?: unknown; customer_pricing?: unknown };
    if (filter.search) {
      const id = typeof model.id === "string" ? model.id.toLowerCase() : "";
      if (!id.includes(filter.search)) return false;
    }
    if (filter.pricedOnly && (model.customer_pricing === null || model.customer_pricing === undefined)) {
      return false;
    }
    return true;
  });
  return { ...record, data: filtered };
}

function parseListCatalogModelsArgs(raw: unknown): { search?: string; capability?: string } {
  const input = parseObjectArgs(raw, ["search", "capability"], "list_catalog_models");
  const search = optionalString(input.search, "search")?.toLowerCase();
  const capability = optionalString(input.capability, "capability");
  if (
    capability !== undefined &&
    ![
      "chat_completions",
      "streaming",
      "embeddings",
      "messages",
      "messages_streaming",
      "generate_content",
      "generate_content_streaming",
      "responses",
      "image_generation",
    ].includes(capability)
  ) {
    throw new Error(
      "capability must be one of chat_completions, streaming, embeddings, messages, messages_streaming, generate_content, generate_content_streaming, responses, image_generation",
    );
  }
  return { search, capability };
}

function filterCatalogModelsResult(
  result: unknown,
  filter: { search?: string; capability?: string },
): unknown {
  if (!filter.search && !filter.capability) return result;
  if (result === null || typeof result !== "object" || Array.isArray(result)) return result;
  const record = result as { object?: unknown; data?: unknown };
  if (!Array.isArray(record.data)) return result;
  const filtered = record.data.filter((item) => {
    if (item === null || typeof item !== "object") return false;
    const model = item as {
      id?: unknown;
      catalog?: unknown;
      capabilities?: Record<string, unknown>;
    };
    if (filter.search) {
      const haystack = JSON.stringify({ id: model.id, catalog: model.catalog }).toLowerCase();
      if (!haystack.includes(filter.search)) return false;
    }
    if (filter.capability) {
      if (model.capabilities?.[filter.capability] !== true) return false;
    }
    return true;
  });
  return { ...record, data: filtered };
}

const CHAT_OPTION_KEYS = new Set(["log_payloads", "evaluation", "routing_context", "task_id"]);

function normalizeGuideOrigin(raw: string): string {
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    throw new Error("origin must be a valid http(s) URL");
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") {
    throw new Error("origin must use http or https");
  }
  if (url.username !== "" || url.password !== "" || url.search !== "" || url.hash !== "") {
    throw new Error("origin must not contain credentials, query, or fragment");
  }
  const path = url.pathname.replace(/\/+$/, "").replace(/\/v1$/, "");
  return `${url.origin}${path}`;
}

function firstString(...values: unknown[]): string | null {
  for (const value of values) {
    if (typeof value === "string" && value.trim() !== "") return value.trim();
  }
  return null;
}

async function handleInspectKey(client: GatewayClient): Promise<unknown> {
  const [rawKey, creditsOutcome, modelsOutcome, profilesOutcome] = await Promise.all([
    inspectKey(client),
    getCredits(client).catch(() => null),
    listModels(client).catch(() => null),
    listProfilesPayload(client).catch(() => null),
  ]);

  const rawRecord =
    rawKey !== null && typeof rawKey === "object" && !Array.isArray(rawKey)
      ? (rawKey as Record<string, unknown>)
      : null;
  const rawKeyData =
    rawRecord && rawRecord.data !== undefined && rawRecord.data !== null && typeof rawRecord.data === "object"
      ? (rawRecord.data as Record<string, unknown>)
      : rawRecord;
  const augmentedKeyData = augmentKeySpendingLimits(rawKeyData) as Record<string, unknown> | null;

  let formattedCredits: Array<Record<string, unknown>> | null = null;
  if (
    creditsOutcome !== null &&
    typeof creditsOutcome === "object" &&
    !Array.isArray(creditsOutcome) &&
    Array.isArray((creditsOutcome as { data?: unknown }).data)
  ) {
    const formatted = formatCreditsPayload(creditsOutcome) as { data: unknown[] };
    const accounts = formatted.data.filter(
      (item): item is Record<string, unknown> =>
        item !== null &&
        typeof item === "object" &&
        !Array.isArray(item) &&
        typeof (item as { currency?: unknown }).currency === "string",
    );
    if (accounts.length > 0 || formatted.data.length === 0) {
      formattedCredits = accounts;
    }
  }

  let callableModelCount: number | null = null;
  if (
    modelsOutcome !== null &&
    typeof modelsOutcome === "object" &&
    !Array.isArray(modelsOutcome) &&
    Array.isArray((modelsOutcome as { data?: unknown }).data)
  ) {
    const models = (modelsOutcome as { data: unknown[] }).data;
    callableModelCount = models.filter(
      (item) =>
        item !== null &&
        typeof item === "object" &&
        !Array.isArray(item) &&
        (item as { callable?: unknown }).callable !== false,
    ).length;
  }

  const primaryCredit = formattedCredits?.[0] ?? null;
  const firstSpendingLimit =
    augmentedKeyData && Array.isArray(augmentedKeyData.spending_limits)
      ? (augmentedKeyData.spending_limits[0] as Record<string, unknown> | undefined)
      : undefined;

  const summary = {
    active_profile: profilesOutcome?.active_profile ?? null,
    profile_source: profilesOutcome?.active_source ?? null,
    project_profile_file: profilesOutcome?.project_profile_file ?? null,
    base_url: client.baseURL,
    key_label: firstString(augmentedKeyData?.label, augmentedKeyData?.name),
    workspace: firstString(
      augmentedKeyData?.workspace,
      augmentedKeyData?.workspace_slug,
      augmentedKeyData?.project_slug,
      augmentedKeyData?.project_id,
    ),
    organization: firstString(
      augmentedKeyData?.organization,
      augmentedKeyData?.organization_slug,
      augmentedKeyData?.organization_id,
    ),
    currency: firstString(primaryCredit?.currency, firstSpendingLimit?.currency),
    balance: firstString(primaryCredit?.available_balance),
    callable_model_count: callableModelCount,
  };

  if (rawRecord && rawRecord.data !== undefined) {
    return {
      ...rawRecord,
      data: augmentedKeyData,
      credits: formattedCredits,
      summary,
    };
  }
  return {
    data: augmentedKeyData,
    credits: formattedCredits,
    summary,
  };
}

async function handleConnectGuide(client: GatewayClient, raw: unknown): Promise<unknown> {
  const input = parseObjectArgs(raw, ["origin", "profile"], "connect_guide");
  const requestedOrigin = optionalString(input.origin, "origin");
  const requestedProfile =
    input.profile === undefined ? undefined : assertProfileName(input.profile);

  const profiles = await listProfilesPayload(client).catch(() => null);
  const defaultOrigin = HOSTED_BASE_URL.replace(/\/v1$/, "");
  const fallbackClientOrigin =
    client.baseURL && client.baseURL !== "not-connected"
      ? client.baseURL.replace(/\/v1\/?$/, "")
      : defaultOrigin;
  const targetOrigin = requestedOrigin
    ? normalizeGuideOrigin(requestedOrigin)
    : (profiles?.active_origin ?? fallbackClientOrigin ?? defaultOrigin);

  const profileNameForCmd = requestedProfile ?? profiles?.active_profile ?? undefined;
  const profileFlag = profileNameForCmd ? ` --profile ${profileNameForCmd}` : "";
  const originFlag = targetOrigin !== defaultOrigin ? ` --origin ${targetOrigin}` : "";

  let authenticated = false;
  let authError: string | null = client.authError ?? null;
  let keyLabel: string | null = null;
  let workspace: string | null = null;
  let organization: string | null = null;
  let invocationAllowed: boolean | null = null;
  let invocationProtocols: string[] | null = null;

  const hasCredential =
    !client.authError && Boolean(client.apiKey && client.apiKey.trim() !== "" && client.apiKey !== "not-connected");

  if (hasCredential) {
    try {
      const keyResult = await inspectKey(client);
      const data =
        keyResult !== null && typeof keyResult === "object" && "data" in keyResult
          ? ((keyResult as { data?: unknown }).data as Record<string, unknown> | null)
          : (keyResult as Record<string, unknown> | null);
      authenticated = true;
      authError = null;
      keyLabel = firstString(data?.label, data?.name);
      workspace = firstString(
        data?.workspace,
        data?.workspace_slug,
        data?.project_slug,
        data?.project_id,
      );
      organization = firstString(
        data?.organization,
        data?.organization_slug,
        data?.organization_id,
      );
      invocationAllowed =
        typeof data?.invocation_allowed === "boolean" ? data.invocation_allowed : null;
      invocationProtocols = Array.isArray(data?.invocation_protocols)
        ? data.invocation_protocols.filter((v): v is string => typeof v === "string")
        : null;
    } catch (error) {
      authenticated = false;
      authError =
        error instanceof GatewayError
          ? error.formatForTool()
          : error instanceof Error
            ? error.message
            : "Could not verify the active Niu credential.";
    }
  } else if (!authError) {
    authError =
      "Not authenticated. No Niu API key or saved connection profile is active for this directory.";
  }

  const activeToolsets =
    client.toolsets && client.toolsets.length > 0 ? [...client.toolsets] : [...DEFAULT_TOOLSETS];

  return {
    authenticated,
    auth_error: authError,
    active_profile: profiles?.active_profile ?? null,
    active_source: profiles?.active_source ?? (authenticated ? "env_api_key" : "unauthenticated"),
    project_profile_file: profiles?.project_profile_file ?? null,
    env_profile_override: profiles?.env_profile_override ?? null,
    mode: profiles?.mode ?? "static_api_key",
    origin: targetOrigin,
    base_url: profiles?.active_base_url ?? `${targetOrigin}/v1`,
    key_label: keyLabel,
    workspace,
    organization,
    invocation_allowed: invocationAllowed,
    invocation_protocols: invocationProtocols,
    saved_profiles: profiles?.profiles ?? [],
    commands: {
      login: `npx @niu-io/agent-connect login${originFlag}${profileFlag}`,
      login_installed: `niu-login${originFlag}${profileFlag}`,
      login_project_local: `npx @niu-io/agent-connect login --local${originFlag}${profileFlag}`,
      login_project_local_installed: `niu-login --local${originFlag}${profileFlag}`,
      pin_existing_profile_locally: `npx @niu-io/agent-connect profile use ${profileNameForCmd ?? "<profile>"} --local`,
      list_profiles: "npx @niu-io/agent-connect profile list",
    },
    browser_connect: {
      url: `${targetOrigin}/connect`,
      guidance: `Run the login command in a terminal to start Niu's browser device-authorization flow at ${targetOrigin}/connect and approve a dedicated, spending-capped workspace API key for this agent. Pass --local to isolate credentials per repository: it writes only the profile name to .niu-profile while storing the secret token privately (0600) in ~/.config/niu/profiles/.`,
    },
    toolsets: {
      active: activeToolsets,
      available_groups: [...ALL_TOOLSET_GROUPS, "all"],
      enable_all_hint:
        "Set NIU_MCP_TOOLSETS=all (or start niu-mcp with --toolsets=all) to expose video, media, evaluations, events, pools, and native protocol tools in tools/list.",
    },
  };
}

function mergeExtraBody(
  target: Record<string, unknown>,
  extraBody: unknown,
  toolName: string,
  reservedKeys: ReadonlySet<string>,
): void {
  if (extraBody === undefined) return;
  if (extraBody === null || typeof extraBody !== "object" || Array.isArray(extraBody)) {
    throw new Error(`${toolName} extra_body must be a plain object`);
  }
  for (const [key, value] of Object.entries(extraBody as Record<string, unknown>)) {
    if (PROTO_KEYS.has(key)) {
      throw new Error(`${toolName} extra_body cannot set ${key}`);
    }
    if (key === "stream" && value === true) {
      throw new Error(`${toolName} does not support stream=true over MCP`);
    }
    if (reservedKeys.has(key) || CHAT_OPTION_KEYS.has(key) || key === "extra_body" || key === "stream") {
      throw new Error(`${toolName} extra_body cannot override ${key}`);
    }
    target[key] = value;
  }
}

function parseChatArgs(
  raw: unknown,
  toolName: string,
): { body: Record<string, unknown>; options: GatewayRequestOptions } {
  enforceMaxArguments(raw, toolName, MAX_MULTIMODAL_ARGUMENTS);
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error(`${toolName} requires model and messages`);
  }
  const input = raw as Record<string, unknown>;
  for (const key of Object.keys(input)) {
    if (PROTO_KEYS.has(key)) {
      throw new Error(`${toolName} does not accept ${key}`);
    }
  }
  if (input.stream === true) {
    throw new Error(`${toolName} does not support stream=true over MCP`);
  }
  const model = assertModelName(input.model, "model");
  if (!Array.isArray(input.messages) || input.messages.length === 0) {
    throw new Error("messages are required");
  }
  const body: Record<string, unknown> = {};
  mergeExtraBody(body, input.extra_body, toolName, new Set(["model", "messages"]));
  body.model = model;
  body.messages = input.messages;
  for (const [key, value] of Object.entries(input)) {
    if (
      key === "model" ||
      key === "messages" ||
      key === "extra_body" ||
      key === "stream" ||
      CHAT_OPTION_KEYS.has(key) ||
      PROTO_KEYS.has(key)
    ) {
      continue;
    }
    if (value !== undefined) {
      body[key] = value;
    }
  }
  const options: GatewayRequestOptions = {
    logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
    evaluation: optionalString(input.evaluation, "evaluation"),
    routingContext: parseRoutingContext(input.routing_context),
    taskId: optionalString(input.task_id, "task_id"),
  };
  return { body, options };
}

async function runCompareModels(client: GatewayClient, raw: unknown): Promise<unknown> {
  enforceMaxArguments(raw, "compare_models", MAX_MULTIMODAL_ARGUMENTS);
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("compare_models requires models and messages");
  }
  const input = raw as Record<string, unknown>;
  for (const key of Object.keys(input)) {
    if (PROTO_KEYS.has(key)) {
      throw new Error(`compare_models does not accept ${key}`);
    }
  }
  if (input.stream === true) {
    throw new Error("compare_models does not support stream=true over MCP");
  }
  if (input.model !== undefined) {
    throw new Error("compare_models uses models (array) instead of model");
  }
  if (!Array.isArray(input.models) || input.models.length === 0 || input.models.length > 5) {
    throw new Error("models must be an array of 1 to 5 model IDs");
  }
  const models = input.models.map((item) => assertModelName(item, "model"));
  if (!Array.isArray(input.messages) || input.messages.length === 0) {
    throw new Error("messages are required");
  }
  const sharedFields: Record<string, unknown> = {};
  mergeExtraBody(
    sharedFields,
    input.extra_body,
    "compare_models",
    new Set(["model", "models", "messages"]),
  );
  for (const [key, value] of Object.entries(input)) {
    if (
      key === "models" ||
      key === "model" ||
      key === "messages" ||
      key === "extra_body" ||
      key === "stream" ||
      CHAT_OPTION_KEYS.has(key) ||
      PROTO_KEYS.has(key)
    ) {
      continue;
    }
    if (value !== undefined) {
      sharedFields[key] = value;
    }
  }
  const options: GatewayRequestOptions = {
    logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
    evaluation: optionalString(input.evaluation, "evaluation"),
    routingContext: parseRoutingContext(input.routing_context),
    taskId: optionalString(input.task_id, "task_id"),
  };

  const results = await Promise.all(
    models.map(async (model) => {
      const started = Date.now();
      try {
        const { data, meta } = await createChatCompletion(
          client,
          { model, messages: input.messages, ...sharedFields },
          options,
        );
        return {
          model,
          ok: true,
          duration_ms: Date.now() - started,
          response: publicChat(data, meta),
        };
      } catch (error) {
        const message =
          error instanceof GatewayError
            ? error.formatForTool()
            : error instanceof Error
              ? error.message
              : "Niu request failed";
        return {
          model,
          ok: false,
          duration_ms: Date.now() - started,
          error: message,
          ...(error instanceof GatewayError && error.status ? { status: error.status } : {}),
          ...(error instanceof GatewayError && error.gatewayCode
            ? { gateway_code: error.gatewayCode }
            : {}),
        };
      }
    }),
  );
  return { results };
}

function publicChat(value: unknown, meta: GatewayMeta = {}): unknown {
  if (value === null || typeof value !== "object") {
    return attachMeta({ model: null, choices: [], usage: null }, meta);
  }
  const response = value as {
    id?: unknown;
    object?: unknown;
    model?: unknown;
    choices?: Array<{ index?: unknown; message?: unknown; finish_reason?: unknown }>;
    usage?: unknown;
  };
  return attachMeta(
    {
      ...(typeof response.id === "string" ? { id: response.id } : {}),
      ...(typeof response.object === "string" ? { object: response.object } : {}),
      model: typeof response.model === "string" ? response.model : null,
      choices: Array.isArray(response.choices)
        ? response.choices.map((choice) => ({
            ...(typeof choice.index === "number" ? { index: choice.index } : {}),
            message: choice.message ?? null,
            finish_reason: choice.finish_reason ?? null,
          }))
        : [],
      usage: response.usage ?? null,
    },
    meta,
  );
}

function parseResponsesArgs(
  raw: unknown,
): { body: Record<string, unknown>; options: GatewayRequestOptions } {
  const input = parseObjectArgs(
    raw,
    [
      "model",
      "input",
      "instructions",
      "max_output_tokens",
      "temperature",
      "top_p",
      "metadata",
      "user",
      "tools",
      "tool_choice",
      "parallel_tool_calls",
      "text",
      "reasoning",
      "truncation",
      "store",
      "log_payloads",
      "evaluation",
      "routing_context",
      "task_id",
    ],
    "create_response",
    MAX_MULTIMODAL_ARGUMENTS,
  );
  const model = assertModelName(input.model, "model");
  let responsesInput: string | unknown[];
  if (typeof input.input === "string") {
    const textInput = optionalString(input.input, "input");
    if (!textInput) throw new Error("input is required");
    responsesInput = textInput;
  } else if (Array.isArray(input.input) && input.input.length > 0) {
    responsesInput = input.input;
  } else {
    throw new Error("input must be a non-empty string or array of input items");
  }
  const body: Record<string, unknown> = { model, input: responsesInput };
  for (const key of [
    "instructions",
    "max_output_tokens",
    "temperature",
    "top_p",
    "metadata",
    "user",
    "tools",
    "tool_choice",
    "parallel_tool_calls",
    "text",
    "reasoning",
    "truncation",
    "store",
  ] as const) {
    if (input[key] !== undefined) body[key] = input[key];
  }
  return {
    body,
    options: {
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
      evaluation: optionalString(input.evaluation, "evaluation"),
      routingContext: parseRoutingContext(input.routing_context),
      taskId: optionalString(input.task_id, "task_id"),
    },
  };
}

function publicResponse(value: unknown, meta: GatewayMeta): unknown {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    return attachMeta(value, meta);
  }
  const response = value as {
    output?: Array<{
      type?: unknown;
      call_id?: unknown;
      name?: unknown;
      arguments?: unknown;
      content?: Array<{ type?: unknown; text?: unknown }>;
    }>;
  };
  const texts: string[] = [];
  const functionCalls: Array<{ call_id: unknown; name: unknown; arguments: unknown }> = [];
  if (Array.isArray(response.output)) {
    for (const item of response.output) {
      if (item?.type === "message" && Array.isArray(item.content)) {
        for (const block of item.content) {
          if (block?.type === "output_text" && typeof block.text === "string") {
            texts.push(block.text);
          }
        }
      } else if (item?.type === "function_call") {
        functionCalls.push({
          call_id: item.call_id,
          name: item.name,
          arguments: item.arguments,
        });
      }
    }
  }
  return attachMeta(
    {
      ...(value as Record<string, unknown>),
      ...(texts.length > 0 ? { output_text: texts.join("") } : {}),
      ...(functionCalls.length > 0 ? { function_calls: functionCalls } : {}),
    },
    meta,
  );
}

function parseMessagesArgs(
  raw: unknown,
): { body: Record<string, unknown>; options: GatewayRequestOptions } {
  const input = parseObjectArgs(
    raw,
    [
      "model",
      "max_tokens",
      "messages",
      "system",
      "temperature",
      "top_p",
      "top_k",
      "stop_sequences",
      "tools",
      "tool_choice",
      "thinking",
      "output_config",
      "metadata",
      "anthropic_beta",
      "log_payloads",
      "evaluation",
      "routing_context",
      "task_id",
    ],
    "create_message",
    MAX_MULTIMODAL_ARGUMENTS,
  );
  const model = assertModelName(input.model, "model");
  if (typeof input.max_tokens !== "number" || !Number.isInteger(input.max_tokens) || input.max_tokens < 1) {
    throw new Error("max_tokens must be a positive integer");
  }
  if (!Array.isArray(input.messages) || input.messages.length === 0) {
    throw new Error("messages are required");
  }
  const body: Record<string, unknown> = {
    model,
    max_tokens: input.max_tokens,
    messages: input.messages,
  };
  for (const key of [
    "system",
    "temperature",
    "top_p",
    "top_k",
    "stop_sequences",
    "tools",
    "tool_choice",
    "thinking",
    "output_config",
    "metadata",
  ] as const) {
    if (input[key] !== undefined) body[key] = input[key];
  }
  let anthropicBeta: string | string[] | undefined;
  if (typeof input.anthropic_beta === "string") {
    anthropicBeta = input.anthropic_beta;
  } else if (Array.isArray(input.anthropic_beta) && input.anthropic_beta.every((item) => typeof item === "string")) {
    anthropicBeta = input.anthropic_beta;
  } else if (input.anthropic_beta !== undefined) {
    throw new Error("anthropic_beta must be a string or array of strings");
  }
  return {
    body,
    options: {
      anthropicBeta,
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
      evaluation: optionalString(input.evaluation, "evaluation"),
      routingContext: parseRoutingContext(input.routing_context),
      taskId: optionalString(input.task_id, "task_id"),
    },
  };
}

function parseSystemOneArgs(raw: unknown): {
  body: Record<string, unknown>;
  options: GatewayRequestOptions;
} {
  const input = parseObjectArgs(
    raw,
    [
      "model",
      "state",
      "questions",
      "assets",
      "extra",
      "danger_zone_images",
      "danger_zone_long_context",
      "log_payloads",
      "evaluation",
      "routing_context",
      "task_id",
    ],
    "create_systemone",
    MAX_MULTIMODAL_ARGUMENTS,
  );
  const model = assertModelName(input.model, "model");
  const state = input.state;
  const validState =
    typeof state === "string" ||
    Array.isArray(state) ||
    (state !== null && typeof state === "object");
  if (!validState) {
    throw new Error("state must be a string, JSON object, or JSON array");
  }
  const questions = input.questions;
  if (questions === null || typeof questions !== "object" || Array.isArray(questions)) {
    throw new Error("questions must be a non-empty object of typed question definitions");
  }
  const qEntries = Object.entries(questions as Record<string, unknown>);
  if (qEntries.length === 0) {
    throw new Error("questions must contain at least one named question");
  }
  for (const [qName, qVal] of qEntries) {
    if (qName.trim() === "") {
      throw new Error("question names must be non-empty");
    }
    if (qVal === null || typeof qVal !== "object" || Array.isArray(qVal)) {
      throw new Error(
        `question "${qName}" must be an object with a non-empty string "type" field (noul, choice, score, or box)`,
      );
    }
    const qObj = qVal as Record<string, unknown>;
    const qType = typeof qObj.type === "string" ? qObj.type.trim() : "";
    if (!qType) {
      throw new Error(`question "${qName}" requires a non-empty string "type" field`);
    }
    if (qType === "choice") {
      const criteria = qObj.criteria;
      if (
        criteria === null ||
        typeof criteria !== "object" ||
        Array.isArray(criteria) ||
        Object.keys(criteria as Record<string, unknown>).length === 0 ||
        Object.keys(criteria as Record<string, unknown>).length > 255
      ) {
        throw new Error(`choice question "${qName}" requires a non-empty criteria object (1-255 options)`);
      }
    } else if (qType === "score") {
      const criteria = qObj.criteria;
      if (!Array.isArray(criteria) || criteria.length === 0 || criteria.length > 10) {
        throw new Error(`score question "${qName}" requires a non-empty criteria array (1-10 levels)`);
      }
    }
  }
  if (input.assets !== undefined) {
    if (
      input.assets === null ||
      typeof input.assets !== "object" ||
      Array.isArray(input.assets) ||
      Object.keys(input.assets as Record<string, unknown>).length === 0
    ) {
      throw new Error("assets must be a non-empty object when provided");
    }
  }
  let extraFields: Record<string, unknown> = {};
  if (input.extra !== undefined) {
    if (input.extra === null || typeof input.extra !== "object" || Array.isArray(input.extra)) {
      throw new Error("extra must be a JSON object when provided");
    }
    extraFields = Object.fromEntries(
      Object.entries(input.extra as Record<string, unknown>).filter(([k]) => !PROTO_KEYS.has(k)),
    );
  }
  const parseDangerZone = (val: unknown, field: string): boolean | string | undefined => {
    if (val === undefined) return undefined;
    if (typeof val === "boolean") return val;
    if (typeof val === "string" && val.trim() !== "") return val.trim();
    throw new Error(`${field} must be a boolean or non-empty string`);
  };
  const body: Record<string, unknown> = {
    ...extraFields,
    model,
    state,
    questions,
    ...(input.assets !== undefined ? { assets: input.assets } : {}),
  };
  return {
    body,
    options: {
      dangerZoneImages: parseDangerZone(input.danger_zone_images, "danger_zone_images"),
      dangerZoneLongContext: parseDangerZone(input.danger_zone_long_context, "danger_zone_long_context"),
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
      evaluation: optionalString(input.evaluation, "evaluation"),
      routingContext: parseRoutingContext(input.routing_context),
      taskId: optionalString(input.task_id, "task_id"),
    },
  };
}

function parseGenerateContentArgs(raw: unknown): {
  model: string;
  body: Record<string, unknown>;
  options: GatewayRequestOptions;
} {
  const input = parseObjectArgs(
    raw,
    [
      "model",
      "contents",
      "systemInstruction",
      "tools",
      "toolConfig",
      "generationConfig",
      "log_payloads",
      "evaluation",
      "routing_context",
      "task_id",
    ],
    "generate_content",
    MAX_MULTIMODAL_ARGUMENTS,
  );
  const model = assertModelName(input.model, "model");
  if (!Array.isArray(input.contents) || input.contents.length === 0) {
    throw new Error("contents are required");
  }
  if (
    input.generationConfig !== undefined &&
    (input.generationConfig === null ||
      typeof input.generationConfig !== "object" ||
      Array.isArray(input.generationConfig))
  ) {
    throw new Error("generationConfig must be an object when provided");
  }
  const body: Record<string, unknown> = {
    contents: input.contents,
    ...(input.generationConfig !== undefined ? { generationConfig: input.generationConfig } : {}),
    ...(input.systemInstruction !== undefined ? { systemInstruction: input.systemInstruction } : {}),
    ...(input.tools !== undefined ? { tools: input.tools } : {}),
    ...(input.toolConfig !== undefined ? { toolConfig: input.toolConfig } : {}),
  };
  return {
    model,
    body,
    options: {
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
      evaluation: optionalString(input.evaluation, "evaluation"),
      routingContext: parseRoutingContext(input.routing_context),
      taskId: optionalString(input.task_id, "task_id"),
    },
  };
}

function parseEmbeddingsArgs(
  raw: unknown,
): { body: Record<string, unknown>; options: GatewayRequestOptions } {
  const input = parseObjectArgs(
    raw,
    ["model", "input", "encoding_format", "dimensions", "user", "log_payloads", "evaluation", "routing_context", "task_id"],
    "create_embeddings",
  );
  const model = assertModelName(input.model, "model");
  const embInput = input.input;
  const validString = typeof embInput === "string" && embInput.trim() !== "";
  const validArray =
    Array.isArray(embInput) &&
    embInput.length > 0 &&
    embInput.every((item) => typeof item === "string" && item.trim() !== "");
  if (!validString && !validArray) {
    throw new Error("input must be a non-empty string or non-empty array of strings");
  }
  const body: Record<string, unknown> = { model, input: embInput };
  for (const key of ["encoding_format", "dimensions", "user"] as const) {
    if (input[key] !== undefined) body[key] = input[key];
  }
  return {
    body,
    options: {
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
      evaluation: optionalString(input.evaluation, "evaluation"),
      routingContext: parseRoutingContext(input.routing_context),
      taskId: optionalString(input.task_id, "task_id"),
    },
  };
}

const VIDEO_DOMAIN_CONTROL_MAP = {
  duration_seconds: "duration",
  resolution: "resolution",
  aspect_ratio: "ratio",
  seed: "seed",
  watermark: "watermark",
  camera_fixed: "camera_fixed",
  return_last_frame: "return_last_frame",
  frames_per_second: "frames_per_second",
} as const;

function parseVideoGenerationArgs(
  raw: unknown,
  toolName: string,
  allowCreateOptions: boolean,
): {
  body: Record<string, unknown>;
  options: GatewayRequestOptions;
  wait?: boolean;
  timeoutMs?: number;
  intervalMs?: number;
} {
  const allowedKeys = [
    "model",
    "prompt",
    "references",
    "content",
    "duration_seconds",
    "resolution",
    "aspect_ratio",
    "seed",
    "watermark",
    "camera_fixed",
    "return_last_frame",
    "frames_per_second",
    "controls",
    ...(allowCreateOptions
      ? ["idempotency_key", "log_payloads", "wait", "timeout_ms", "interval_ms"]
      : []),
  ];
  const input = parseObjectArgs(raw, allowedKeys, toolName, MAX_INLINE_IMAGE_ARGUMENTS);
  const model = assertModelName(input.model, "model");

  const content: Array<Record<string, unknown>> = [];
  if (input.content !== undefined) {
    if (input.prompt !== undefined || input.references !== undefined) {
      throw new Error("Specify either content or prompt/references, not both");
    }
    if (!Array.isArray(input.content) || input.content.length === 0) {
      throw new Error("content must be a non-empty array");
    }
    for (const item of input.content) {
      if (item === null || typeof item !== "object" || Array.isArray(item)) {
        throw new Error("Each content item must be an object");
      }
      content.push(item as Record<string, unknown>);
    }
  } else {
    if (input.prompt !== undefined) {
      const prompt = optionalString(input.prompt, "prompt");
      if (prompt) content.push({ type: "text", text: prompt });
    }
    if (input.references !== undefined) {
      if (!Array.isArray(input.references)) {
        throw new Error("references must be an array");
      }
      for (const ref of input.references) {
        if (ref === null || typeof ref !== "object" || Array.isArray(ref)) {
          throw new Error("Each reference must be an object");
        }
        const refObj = ref as {
          kind?: unknown;
          url?: unknown;
          asset_id?: unknown;
          role?: unknown;
        };
        const role =
          refObj.role === undefined ? {} : { role: optionalString(refObj.role, "reference.role") };
        if (refObj.asset_id !== undefined) {
          const assetId = assertUuid(refObj.asset_id, "Niu asset UUID");
          content.push({
            type: "provider_asset",
            provider_asset: { id: assetId },
            ...role,
          });
          continue;
        }
        const url = optionalString(refObj.url, "reference.url");
        if (!url) throw new Error("reference.url is required");
        if (refObj.kind === "image") {
          content.push({ type: "image_url", image_url: { url }, ...role });
        } else if (refObj.kind === "audio") {
          content.push({ type: "audio_url", audio_url: { url }, ...role });
        } else if (refObj.kind === "video") {
          content.push({ type: "video_url", video_url: { url }, ...role });
        } else {
          throw new Error("reference.kind must be image, audio, or video");
        }
      }
    }
  }
  if (content.length === 0) {
    throw new Error("Provide a prompt, references, or content");
  }

  const body: Record<string, unknown> = { model, content };
  const reservedControlNames = new Set([
    "model",
    "content",
    ...Object.keys(VIDEO_DOMAIN_CONTROL_MAP),
    ...Object.values(VIDEO_DOMAIN_CONTROL_MAP),
  ]);

  if (input.controls !== undefined) {
    if (
      input.controls === null ||
      typeof input.controls !== "object" ||
      Array.isArray(input.controls)
    ) {
      throw new Error("controls must be an object");
    }
    for (const [key, value] of Object.entries(input.controls as Record<string, unknown>)) {
      if (
        reservedControlNames.has(key) ||
        key === "__proto__" ||
        key === "constructor" ||
        key === "prototype"
      ) {
        throw new Error(`control ${key} conflicts with a named generation field`);
      }
      body[key] = value;
    }
  }

  for (const [sourceKey, targetKey] of Object.entries(VIDEO_DOMAIN_CONTROL_MAP)) {
    const val = input[sourceKey];
    if (val === undefined) continue;
    body[targetKey] = val;
  }

  return {
    body,
    options: {
      idempotencyKey: optionalString(input.idempotency_key, "idempotency_key"),
      logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
    },
    wait: optionalBoolean(input.wait, "wait"),
    timeoutMs: input.timeout_ms === undefined ? undefined : Number(input.timeout_ms),
    intervalMs: input.interval_ms === undefined ? undefined : Number(input.interval_ms),
  };
}

const ALLOWED_OUTPUT_EXTENSIONS = /\.(?:mp4|webm|mov|png|jpg|jpeg|webp|gif)$/i;

function validateOutputPath(outputPath: string): string {
  if (outputPath.includes("\0")) {
    throw new Error("output_path must not contain null bytes");
  }
  const segments = outputPath.split(/[\\/]+/);
  if (segments.includes("..")) {
    throw new Error("output_path must not contain '..' path traversal segments");
  }
  const filename = segments[segments.length - 1] ?? "";
  if (!filename || !ALLOWED_OUTPUT_EXTENSIONS.test(filename)) {
    throw new Error(
      "output_path must have a valid media extension (.mp4, .webm, .mov, .png, .jpg, .jpeg, .webp, .gif)",
    );
  }
  return outputPath;
}

async function handleCreateImage(client: GatewayClient, raw: unknown): Promise<ToolResult> {
  const input = parseObjectArgs(
    raw,
    [
      "model",
      "prompt",
      "n",
      "size",
      "aspect_ratio",
      "quality",
      "style",
      "response_format",
      "output_format",
      "background",
      "user",
      "output_path",
      "include_base64_image",
      "log_payloads",
      "task_id",
    ],
    "create_image",
  );
  const model = assertModelName(input.model, "model");
  const prompt = optionalString(input.prompt, "prompt");
  if (!prompt || !prompt.trim()) {
    throw new Error("prompt is required");
  }
  const rawOutputPath = optionalString(input.output_path, "output_path");
  const outputPath = rawOutputPath === undefined ? undefined : validateOutputPath(rawOutputPath);
  const includeBase64Image =
    optionalBoolean(input.include_base64_image, "include_base64_image") ?? !outputPath;

  const body: Record<string, unknown> = { model, prompt };
  for (const key of [
    "n",
    "size",
    "aspect_ratio",
    "quality",
    "style",
    "response_format",
    "output_format",
    "background",
    "user",
  ] as const) {
    if (input[key] !== undefined) body[key] = input[key];
  }
  const options: GatewayRequestOptions = {
    logPayloads: optionalBoolean(input.log_payloads, "log_payloads"),
    taskId: optionalString(input.task_id, "task_id"),
  };
  const { data, meta } = await createImage(client, body, options);
  const record =
    data !== null && typeof data === "object" ? (data as Record<string, unknown>) : {};
  const items = Array.isArray(record.data) ? record.data : [];
  const mimeFromFormat =
    input.output_format === "jpeg"
      ? "image/jpeg"
      : input.output_format === "webp"
        ? "image/webp"
        : "image/png";

  const summarizedItems: Array<Record<string, unknown>> = [];
  const imageBlocks: ToolContentItem[] = [];
  for (let i = 0; i < items.length; i += 1) {
    const entry =
      items[i] !== null && typeof items[i] === "object"
        ? (items[i] as Record<string, unknown>)
        : {};
    const b64 = typeof entry.b64_json === "string" ? entry.b64_json : undefined;
    const url = typeof entry.url === "string" ? entry.url : undefined;
    const revisedPrompt =
      typeof entry.revised_prompt === "string" ? entry.revised_prompt : undefined;
    let savedTo: string | undefined;
    let byteLength: number | undefined;
    if (b64) {
      const bytes = base64ToBytes(b64);
      byteLength = bytes.byteLength;
      if (outputPath && i === 0) {
        if (!client.writeBinaryFile) {
          throw new Error("Local file writing is not configured on this MCP client");
        }
        savedTo = await client.writeBinaryFile(outputPath, bytes);
      }
      if (includeBase64Image) {
        imageBlocks.push({ type: "image", data: b64, mimeType: mimeFromFormat });
      }
    }
    summarizedItems.push({
      index: i,
      ...(url ? { url } : {}),
      ...(byteLength !== undefined ? { bytes: byteLength } : {}),
      ...(savedTo ? { saved_to: savedTo } : {}),
      ...(revisedPrompt ? { revised_prompt: revisedPrompt } : {}),
    });
  }

  const summary = attachMeta(
    {
      model: typeof record.model === "string" ? record.model : model,
      created: typeof record.created === "number" ? record.created : null,
      images: summarizedItems,
      usage: record.usage ?? null,
    },
    meta,
  );
  return { content: [{ type: "text", text: JSON.stringify(summary) }, ...imageBlocks] };
}

async function handleDownloadVideoResult(
  client: GatewayClient,
  raw: unknown,
): Promise<ToolResult> {
  const input = parseObjectArgs(
    raw,
    ["id", "kind", "refresh", "output_path", "include_base64_image"],
    "download_video_result",
  );
  const id = assertUuid(input.id, "video job UUID");
  if (input.kind !== "video" && input.kind !== "last_frame") {
    throw new Error("kind must be video or last_frame");
  }
  const kind = input.kind;
  const refresh = optionalBoolean(input.refresh, "refresh") ?? false;
  const rawOutputPath = optionalString(input.output_path, "output_path");
  const outputPath = rawOutputPath === undefined ? undefined : validateOutputPath(rawOutputPath);
  const includeBase64Image =
    optionalBoolean(input.include_base64_image, "include_base64_image") ?? false;

  if (kind === "video" && !outputPath) {
    throw new Error("output_path is required when downloading a video result");
  }

  const { bytes, contentType, meta } = await retrieveVideoResult(client, id, kind, refresh);
  let savedTo: string | undefined;
  if (outputPath) {
    if (!client.writeBinaryFile) {
      throw new Error("Local file writing is not configured on this MCP client");
    }
    savedTo = await client.writeBinaryFile(outputPath, bytes);
  }

  const summary = attachMeta(
    {
      id,
      kind,
      refreshed: refresh,
      content_type: contentType,
      bytes: bytes.byteLength,
      ...(savedTo ? { saved_to: savedTo } : {}),
    },
    meta,
  );

  const content: ToolContentItem[] = [{ type: "text", text: JSON.stringify(summary) }];
  if (kind === "last_frame" && (includeBase64Image || !outputPath)) {
    const mimeType =
      contentType && contentType.startsWith("image/")
        ? contentType.split(";")[0]!.trim()
        : "image/png";
    content.push({
      type: "image",
      data: bytesToBase64(bytes),
      mimeType,
    });
  }
  return { content };
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function base64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function mediaQuery(input: {
  model: string;
  after?: string;
  limit?: number;
  group_id?: string;
  expected_revision?: string;
}): string {
  const model = assertModelName(input.model, "model");
  const params = new URLSearchParams({ model });
  if (input.after !== undefined) {
    params.set("after", assertUuid(input.after, "cursor UUID"));
  }
  if (input.group_id !== undefined) {
    params.set("group_id", assertUuid(input.group_id, "group_id UUID"));
  }
  if (input.limit !== undefined) {
    if (!Number.isSafeInteger(input.limit) || input.limit < 1 || input.limit > 100) {
      throw new Error("limit must be an integer between 1 and 100");
    }
    params.set("limit", String(input.limit));
  }
  if (input.expected_revision !== undefined) {
    if (!/^[1-9][0-9]*$/.test(input.expected_revision)) {
      throw new Error("expected_revision must be a positive decimal integer string");
    }
    params.set("expected_revision", input.expected_revision);
  }
  return `?${params.toString()}`;
}

async function handleMediaAssetGroups(client: GatewayClient, raw: unknown): Promise<unknown> {
  const input = parseObjectArgs(
    raw,
    [
      "action",
      "model",
      "id",
      "name",
      "description",
      "expected_revision",
      "after",
      "limit",
      "idempotency_key",
    ],
    "media_asset_groups",
  );
  const action = optionalString(input.action, "action");
  const model = assertModelName(input.model, "model");
  const idempotencyKey = optionalString(input.idempotency_key, "idempotency_key");

  switch (action) {
    case "list":
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/groups${mediaQuery({
          model,
          after: optionalString(input.after, "after"),
          limit: input.limit === undefined ? undefined : Number(input.limit),
        })}`,
      );
    case "create": {
      const name = optionalString(input.name, "name");
      if (!name) throw new Error("name is required to create an asset group");
      return requestMediaEndpoint(
        client,
        "POST",
        "/media/groups",
        {
          model,
          name,
          ...(input.description !== undefined ? { description: String(input.description) } : {}),
        },
        { idempotencyKey },
      );
    }
    case "get": {
      const id = assertUuid(input.id, "asset group UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/groups/${encodeURIComponent(id)}${mediaQuery({ model })}`,
      );
    }
    case "update": {
      const id = assertUuid(input.id, "asset group UUID");
      return requestMediaEndpoint(
        client,
        "PATCH",
        `/media/groups/${encodeURIComponent(id)}`,
        {
          model,
          ...(input.name !== undefined ? { name: String(input.name) } : {}),
          ...(input.description !== undefined ? { description: String(input.description) } : {}),
          ...(input.expected_revision !== undefined
            ? { expected_revision: String(input.expected_revision) }
            : {}),
        },
        { idempotencyKey },
      );
    }
    case "delete": {
      const id = assertUuid(input.id, "asset group UUID");
      return requestMediaEndpoint(
        client,
        "DELETE",
        `/media/groups/${encodeURIComponent(id)}${mediaQuery({
          model,
          expected_revision: optionalString(input.expected_revision, "expected_revision"),
        })}`,
        undefined,
        { idempotencyKey },
      );
    }
    case "refresh": {
      const id = assertUuid(input.id, "asset group UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/groups/${encodeURIComponent(id)}/refresh${mediaQuery({ model })}`,
      );
    }
    default:
      throw new Error("action must be list, create, get, update, delete, or refresh");
  }
}

async function handleMediaAssets(client: GatewayClient, raw: unknown): Promise<unknown> {
  const input = parseObjectArgs(
    raw,
    [
      "action",
      "model",
      "id",
      "group_id",
      "url",
      "name",
      "kind",
      "expected_revision",
      "after",
      "limit",
      "idempotency_key",
    ],
    "media_assets",
  );
  const action = optionalString(input.action, "action");
  const model = assertModelName(input.model, "model");
  const idempotencyKey = optionalString(input.idempotency_key, "idempotency_key");

  switch (action) {
    case "list":
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/assets${mediaQuery({
          model,
          group_id: optionalString(input.group_id, "group_id"),
          after: optionalString(input.after, "after"),
          limit: input.limit === undefined ? undefined : Number(input.limit),
        })}`,
      );
    case "create": {
      const groupId = assertUuid(input.group_id, "group_id UUID");
      const url = optionalString(input.url, "url");
      if (!url) throw new Error("url is required to create a media asset");
      if (input.kind !== "image" && input.kind !== "video" && input.kind !== "audio") {
        throw new Error("kind must be image, video, or audio");
      }
      return requestMediaEndpoint(
        client,
        "POST",
        "/media/assets",
        {
          model,
          group_id: groupId,
          url,
          kind: input.kind,
          ...(input.name !== undefined ? { name: String(input.name) } : {}),
        },
        { idempotencyKey },
      );
    }
    case "get": {
      const id = assertUuid(input.id, "media asset UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/assets/${encodeURIComponent(id)}${mediaQuery({ model })}`,
      );
    }
    case "rename": {
      const id = assertUuid(input.id, "media asset UUID");
      const name = optionalString(input.name, "name");
      if (!name) throw new Error("name is required to rename a media asset");
      return requestMediaEndpoint(
        client,
        "PATCH",
        `/media/assets/${encodeURIComponent(id)}`,
        {
          model,
          name,
          ...(input.expected_revision !== undefined
            ? { expected_revision: String(input.expected_revision) }
            : {}),
        },
        { idempotencyKey },
      );
    }
    case "delete": {
      const id = assertUuid(input.id, "media asset UUID");
      return requestMediaEndpoint(
        client,
        "DELETE",
        `/media/assets/${encodeURIComponent(id)}${mediaQuery({
          model,
          expected_revision: optionalString(input.expected_revision, "expected_revision"),
        })}`,
        undefined,
        { idempotencyKey },
      );
    }
    case "refresh": {
      const id = assertUuid(input.id, "media asset UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/assets/${encodeURIComponent(id)}/refresh${mediaQuery({ model })}`,
      );
    }
    default:
      throw new Error("action must be list, create, get, rename, delete, or refresh");
  }
}

async function handleMediaAssetOperations(client: GatewayClient, raw: unknown): Promise<unknown> {
  const input = parseObjectArgs(
    raw,
    ["action", "model", "id", "idempotency_key", "operation", "after", "limit"],
    "media_asset_operations",
  );
  const action = optionalString(input.action, "action");
  const model = assertModelName(input.model, "model");

  switch (action) {
    case "list":
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/operations${mediaQuery({
          model,
          after: optionalString(input.after, "after"),
          limit: input.limit === undefined ? undefined : Number(input.limit),
        })}`,
      );
    case "get": {
      const id = assertUuid(input.id, "asset operation UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/operations/${encodeURIComponent(id)}${mediaQuery({ model })}`,
      );
    }
    case "get_by_idempotency": {
      const key = assertUuid(input.idempotency_key, "idempotency_key UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/operations/by-idempotency/${encodeURIComponent(key)}${mediaQuery({ model })}`,
      );
    }
    case "prepare": {
      const key = assertUuid(input.idempotency_key, "idempotency_key UUID");
      if (input.operation === null || typeof input.operation !== "object" || Array.isArray(input.operation)) {
        throw new Error("operation object is required for prepare");
      }
      return requestMediaEndpoint(
        client,
        "POST",
        "/media/operations/prepare",
        { ...(input.operation as Record<string, unknown>), model },
        { idempotencyKey: key },
      );
    }
    case "dispatch": {
      const id = assertUuid(input.id, "asset operation UUID");
      const key = assertUuid(input.idempotency_key, "idempotency_key UUID");
      if (input.operation === null || typeof input.operation !== "object" || Array.isArray(input.operation)) {
        throw new Error("operation object is required for dispatch");
      }
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/operations/${encodeURIComponent(id)}/dispatch`,
        { ...(input.operation as Record<string, unknown>), model },
        { idempotencyKey: key },
      );
    }
    case "cancel": {
      const id = assertUuid(input.id, "asset operation UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/operations/${encodeURIComponent(id)}/cancel${mediaQuery({ model })}`,
      );
    }
    default:
      throw new Error(
        "action must be list, get, get_by_idempotency, prepare, dispatch, or cancel",
      );
  }
}

async function handleMediaVerificationSessions(
  client: GatewayClient,
  raw: unknown,
): Promise<unknown> {
  const input = parseObjectArgs(
    raw,
    [
      "action",
      "model",
      "id",
      "subject_name",
      "return_url",
      "after",
      "limit",
      "idempotency_key",
    ],
    "media_verification_sessions",
  );
  const action = optionalString(input.action, "action");
  const model = assertModelName(input.model, "model");
  const idempotencyKey = optionalString(input.idempotency_key, "idempotency_key");

  switch (action) {
    case "list":
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/verifications${mediaQuery({
          model,
          after: optionalString(input.after, "after"),
          limit: input.limit === undefined ? undefined : Number(input.limit),
        })}`,
      );
    case "create":
      return requestMediaEndpoint(
        client,
        "POST",
        "/media/verifications",
        {
          model,
          ...(input.subject_name !== undefined
            ? { subject_name: String(input.subject_name) }
            : {}),
          ...(input.return_url !== undefined ? { return_url: String(input.return_url) } : {}),
        },
        { idempotencyKey },
      );
    case "get": {
      const id = assertUuid(input.id, "verification session UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/verifications/${encodeURIComponent(id)}${mediaQuery({ model })}`,
      );
    }
    case "refresh": {
      const id = assertUuid(input.id, "verification session UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/verifications/${encodeURIComponent(id)}/refresh${mediaQuery({ model })}`,
      );
    }
    case "link": {
      const id = assertUuid(input.id, "verification session UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/verifications/${encodeURIComponent(id)}/link${mediaQuery({ model })}`,
      );
    }
    default:
      throw new Error("action must be list, create, get, refresh, or link");
  }
}

async function handleMediaImageIngestions(
  client: GatewayClient,
  raw: unknown,
): Promise<unknown> {
  const input = parseObjectArgs(
    raw,
    [
      "action",
      "id",
      "read_id",
      "image",
      "valid_for_seconds",
      "source_id",
      "group_intent_id",
      "authorization_id",
      "confirm_ingestion",
      "before",
    ],
    "media_image_ingestions",
    MAX_INLINE_IMAGE_ARGUMENTS,
  );
  const action = optionalString(input.action, "action");

  switch (action) {
    case "prepare_source": {
      const image = optionalString(input.image, "image");
      if (!image || !image.startsWith("data:image/")) {
        throw new Error("image must be a data:image/ data URL");
      }
      const validForSeconds = Number(input.valid_for_seconds);
      if (!Number.isInteger(validForSeconds) || validForSeconds < 1 || validForSeconds > 900) {
        throw new Error("valid_for_seconds must be an integer from 1 to 900");
      }
      return requestMediaEndpoint(client, "POST", "/media/image-sources", {
        image,
        valid_for_seconds: validForSeconds,
      });
    }
    case "erase_source": {
      const id = assertUuid(input.id, "image source UUID");
      await requestMediaEndpoint(
        client,
        "DELETE",
        `/media/image-sources/${encodeURIComponent(id)}`,
      );
      return { erased: true, id };
    }
    case "list": {
      const before =
        input.before === undefined
          ? undefined
          : assertUuid(input.before, "image ingestion cursor UUID");
      const suffix = before ? `?before=${encodeURIComponent(before)}` : "";
      return requestMediaEndpoint(client, "GET", `/media/image-ingestions${suffix}`);
    }
    case "prepare_consent": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      const sourceId = assertUuid(input.source_id, "source_id UUID");
      const groupIntentId = assertUuid(input.group_intent_id, "group_intent_id UUID");
      const authorizationId = assertUuid(input.authorization_id, "authorization_id UUID");
      const validForSeconds = Number(input.valid_for_seconds);
      if (
        input.confirm_ingestion !== true ||
        !Number.isInteger(validForSeconds) ||
        validForSeconds < 1 ||
        validForSeconds > 900
      ) {
        throw new Error(
          "confirm_ingestion must be true and valid_for_seconds must be an integer from 1 to 900",
        );
      }
      return requestMediaEndpoint(
        client,
        "PUT",
        `/media/image-ingestions/${encodeURIComponent(id)}`,
        {
          source_id: sourceId,
          group_intent_id: groupIntentId,
          authorization_id: authorizationId,
          valid_for_seconds: validForSeconds,
          confirm_ingestion: true,
        },
      );
    }
    case "get_consent": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/image-ingestions/${encodeURIComponent(id)}`,
      );
    }
    case "revoke_consent": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      await requestMediaEndpoint(
        client,
        "DELETE",
        `/media/image-ingestions/${encodeURIComponent(id)}`,
      );
      return { revoked: true, id };
    }
    case "dispatch": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/image-ingestions/${encodeURIComponent(id)}/dispatch`,
        {},
      );
    }
    case "get_readiness": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      const readId = assertUuid(input.read_id, "read_id UUID");
      return requestMediaEndpoint(
        client,
        "GET",
        `/media/image-ingestions/${encodeURIComponent(id)}/readiness/${encodeURIComponent(readId)}`,
      );
    }
    case "refresh_readiness": {
      const id = assertUuid(input.id, "image ingestion consent UUID");
      const readId = assertUuid(input.read_id, "read_id UUID");
      return requestMediaEndpoint(
        client,
        "POST",
        `/media/image-ingestions/${encodeURIComponent(id)}/readiness/${encodeURIComponent(readId)}`,
        {},
      );
    }
    default:
      throw new Error(
        "action must be prepare_source, erase_source, list, prepare_consent, get_consent, revoke_consent, dispatch, get_readiness, or refresh_readiness",
      );
  }
}

const ROUTING_CONTEXT_SCHEMA = {
  type: "object",
  additionalProperties: false,
  description:
    "Optional x-niu-routing-context object ({ task?, stage? }) for version 2 Auto workspace routing policies (pool/<slug>). Provide task, stage, or both as lowercase tokens up to 64 characters.",
  properties: {
    task: { type: "string", pattern: "^[a-z0-9](?:[a-z0-9._-]*[a-z0-9])?$", maxLength: 64 },
    stage: { type: "string", pattern: "^[a-z0-9](?:[a-z0-9._-]*[a-z0-9])?$", maxLength: 64 },
  },
} as const;

export const toolDefinitions = [
  {
    name: "connect_guide",
    title: "Niu connection & onboarding guide",
    description:
      "Inspect the current Niu authentication and profile state (works even when unauthenticated) and get exact runnable CLI commands (`npx @niu-io/agent-connect login` / `niu-login`), project-local `.niu-profile` isolation (`--local`), and browser `/connect` guidance for granting a dedicated spending-capped workspace API key.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        origin: {
          type: "string",
          description: "Optional target Niu gateway origin URL (defaults to active profile origin or https://niu.io).",
        },
        profile: {
          type: "string",
          pattern: "^[a-z0-9][a-z0-9._-]{0,39}$",
          description: "Optional profile name to include in the generated login commands.",
        },
      },
    },
    annotations: {
      readOnlyHint: true,
      destructiveHint: false,
      idempotentHint: true,
      openWorldHint: false,
    },
  },
  ...profileToolDefinitions,
  ...evaluationToolDefinitions,
  ...eventToolDefinitions,
  ...poolToolDefinitions,
  {
    name: "inspect_key",
    description:
      "Inspect the current workspace API key along with active profile context, credit balance summary (best-effort /v1/credits), callable model count (best-effort /v1/models), label, allowed_models, invocation_allowed, invocation_protocols, management_capabilities, expires_at_ms, spending_limits (human-readable decimals + exact *_nanos), rate_limits, 60-second usage_window, and allowed_cidrs. Never exposes secret tokens or Provider procurement costs.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
  },
  {
    name: "get_credits",
    description:
      "Read customer-facing prepaid credit balances, holds, and credit limits per currency (GET /v1/credits) for the authenticated API key's organization, returning human-readable decimal strings (available_balance, ledger_balance, reserved_balance, credit_limit) alongside exact *_nanos fields.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
    annotations: {
      readOnlyHint: true,
      destructiveHint: false,
      idempotentHint: true,
      openWorldHint: false,
    },
  },
  {
    name: "list_models",
    description:
      "List the models available to this workspace API key, including customer prices when Niu publishes them (augmented with human-readable prompt_per_million / completion_per_million decimals alongside exact nanounits). Prices are customer charges; Provider cost and platform margin are not available.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        search: {
          type: "string",
          description: "Optional case-insensitive substring filter on model id.",
        },
        priced_only: {
          type: "boolean",
          description: "When true, only return models that have a published customer_pricing schedule.",
        },
      },
    },
  },
  {
    name: "list_catalog_models",
    description:
      "List public Niu catalog models along with customer metadata, standard customer pricing (with human-readable prompt_per_million / completion_per_million decimals alongside nanounits), and supported protocol capabilities. The owned_by field identifies the Niu route owner, not the upstream model developer.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        search: {
          type: "string",
          description: "Optional case-insensitive substring filter on model id or catalog metadata.",
        },
        capability: {
          type: "string",
          enum: [
            "chat_completions",
            "streaming",
            "embeddings",
            "messages",
            "messages_streaming",
            "generate_content",
            "generate_content_streaming",
            "responses",
            "image_generation",
          ],
          description: "Optional protocol capability filter.",
        },
      },
    },
  },
  {
    name: "get_generation",
    description:
      "Retrieve token breakdown (prompt, completion, cached input, cache write, reasoning), phase latency timings, guardrail outcome, and customer charge (including human-readable amount and display label alongside exact amount_nanos) for a generation attempt UUID.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: {
          type: "string",
          description: "Canonical generation attempt UUID (from x-niu-attempt-id / attempt_id).",
        },
      },
    },
  },
  {
    name: "list_recent_requests",
    description:
      "List recent generation attempts in the authenticated API key's workspace, with token usage, latency timings, execution status, failure diagnostics, and human-readable customer charges alongside exact nanounits. Filter by model, execution status, or operation_id to inspect retry chains.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        limit: {
          type: "integer",
          minimum: 1,
          maximum: 50,
          description: "Maximum number of recent requests to return (1-50, default 20).",
        },
        after: {
          type: "string",
          description: "Pagination cursor UUID returned in next_after.",
        },
        model: {
          type: "string",
          description: "Filter by exact public model alias.",
        },
        status: {
          type: "string",
          enum: ["confirmed_completed", "confirmed_not_executed", "may_have_executed"],
          description: "Filter by execution status.",
        },
        operation_id: {
          type: "string",
          description: "Filter by Niu operation UUID to inspect all attempts in a retry chain.",
        },
      },
    },
  },
  {
    name: "create_chat_completion",
    description:
      "Send an OpenAI/OpenRouter-compatible chat completion to Niu using a model id returned by list_models. The model is required and is sent unchanged. Passes through OpenAI and OpenRouter parameters (sampling, response_format, reasoning/reasoning_effort, provider, transforms, metadata, logprobs, top_logprobs, n, modalities, plugins, tools, extra_body), plus Niu headers (log_payloads, evaluation, routing_context, task_id). Supports up to 20 MiB multimodal payloads.",
    inputSchema: {
      type: "object",
      additionalProperties: true,
      required: ["model", "messages"],
      properties: {
        model: { type: "string", minLength: 1 },
        messages: {
          type: "array",
          minItems: 1,
          items: { type: "object" },
        },
        temperature: { type: "number" },
        top_p: { type: "number" },
        max_tokens: { type: "integer", minimum: 1 },
        max_completion_tokens: { type: "integer", minimum: 1 },
        n: { type: "integer", minimum: 1 },
        logprobs: { type: "boolean" },
        top_logprobs: { type: "integer", minimum: 0 },
        stop: {
          oneOf: [
            { type: "string" },
            { type: "array", items: { type: "string" } },
          ],
        },
        presence_penalty: { type: "number" },
        frequency_penalty: { type: "number" },
        seed: { type: "integer" },
        user: { type: "string" },
        response_format: {
          type: "object",
          description: "Structured output format: {type: 'text'}, {type: 'json_object'}, or {type: 'json_schema', json_schema: {name, schema, strict?}}.",
        },
        reasoning: {
          type: "object",
          description:
            "Reasoning token configuration: {enabled?: boolean, effort?: 'none'|'minimal'|'low'|'medium'|'high'|'xhigh', max_tokens?: number, exclude?: boolean}.",
          properties: {
            enabled: {
              type: "boolean",
              description: "Enable or disable reasoning tokens.",
            },
            effort: {
              type: "string",
              enum: ["none", "minimal", "low", "medium", "high", "xhigh"],
              description: "Reasoning effort level.",
            },
            max_tokens: {
              type: "integer",
              minimum: 0,
              description: "Explicit reasoning token budget below the output limit.",
            },
            exclude: {
              type: "boolean",
              description: "Omit reasoning text from the returned message while retaining reasoning execution.",
            },
          },
          additionalProperties: false,
        },
        reasoning_effort: {
          type: "string",
          enum: ["none", "minimal", "low", "medium", "high", "xhigh"],
          description:
            "Reasoning effort level ('none', 'minimal', 'low', 'medium', 'high', 'xhigh'). Compatible with reasoning.enabled or a matching reasoning.effort.",
        },
        include_reasoning: {
          type: "boolean",
          description: "OpenRouter-compatible flag controlling whether reasoning tokens are included.",
        },
        modalities: {
          type: "array",
          minItems: 1,
          items: { type: "string" },
          description:
            "Requested output modalities, e.g. ['image', 'text'] on image-capable models.",
        },
        image_config: {
          type: "object",
          description:
            "Optional OpenRouter-compatible image sizing hints: {aspect_ratio?: string, image_size?: string}.",
        },
        provider: {
          type: "object",
          description: "Optional OpenRouter-compatible provider routing preferences.",
        },
        transforms: {
          type: "array",
          items: { type: "string" },
          description: "Optional OpenRouter-compatible prompt transforms.",
        },
        metadata: {
          type: "object",
          description: "Optional request metadata object.",
        },
        plugins: {
          type: "array",
          items: { type: "object" },
          description: "Optional OpenRouter-compatible plugin specifications.",
        },
        extra_body: {
          type: "object",
          description: "Optional extra provider/OpenRouter body fields merged into the outgoing JSON request.",
        },
        tools: {
          type: "array",
          items: { type: "object" },
          description: "Function tool definitions forwarded to the model; Niu returns tool_calls without executing them.",
        },
        tool_choice: {
          oneOf: [{ type: "string" }, { type: "object" }],
        },
        parallel_tool_calls: { type: "boolean" },
        log_payloads: {
          type: "boolean",
          description: "Set false to send x-niu-log-payloads: false and opt out of 24h request/response payload retention.",
        },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: {
          type: "string",
          description: "Optional X-Niu-Task-ID correlation tag (1-200 printable ASCII chars) to group related requests in workspace activity.",
        },
      },
    },
  },
  {
    name: "compare_models",
    description:
      "Send the same chat messages concurrently to 1-5 explicit Niu models and return each model's completion, latency (duration_ms), usage, and attempt_id side-by-side. Every model is required to be explicitly listed; the server never chooses or substitutes a model. Passes through OpenAI/OpenRouter parameters and supports up to 20 MiB multimodal payloads.",
    inputSchema: {
      type: "object",
      additionalProperties: true,
      required: ["models", "messages"],
      properties: {
        models: {
          type: "array",
          minItems: 1,
          maxItems: 5,
          items: { type: "string", minLength: 1 },
          description: "Explicit list of 1 to 5 model IDs from list_models.",
        },
        messages: {
          type: "array",
          minItems: 1,
          items: { type: "object" },
        },
        temperature: { type: "number" },
        top_p: { type: "number" },
        max_tokens: { type: "integer", minimum: 1 },
        max_completion_tokens: { type: "integer", minimum: 1 },
        response_format: { type: "object" },
        reasoning: { type: "object" },
        reasoning_effort: { type: "string" },
        extra_body: { type: "object" },
        log_payloads: { type: "boolean" },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "create_response",
    description:
      "Create a native OpenAI Response (/v1/responses) on routes with supports_responses enabled. Supports string or multi-turn item array input, client function tools, structured JSON Schema text.format, reasoning controls, truncation, and unpriced input_image inputs (stateless only).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "input"],
      properties: {
        model: { type: "string", minLength: 1 },
        input: {
          oneOf: [
            { type: "string", minLength: 1 },
            { type: "array", minItems: 1, items: { type: "object" } },
          ],
        },
        instructions: { type: "string" },
        max_output_tokens: { type: "integer", minimum: 1 },
        temperature: { type: "number" },
        top_p: { type: "number" },
        metadata: {
          type: "object",
          additionalProperties: { type: "string" },
        },
        user: { type: "string" },
        tools: { type: "array", items: { type: "object" } },
        tool_choice: {
          oneOf: [
            { type: "string", enum: ["none", "auto", "required"] },
            { type: "object" },
          ],
        },
        parallel_tool_calls: { type: "boolean" },
        text: { type: "object" },
        reasoning: { type: "object" },
        truncation: { type: "string", enum: ["disabled", "auto"] },
        store: { type: "boolean", enum: [false] },
        log_payloads: { type: "boolean" },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "create_message",
    description:
      "Create a native Anthropic Message (/v1/messages) on Niu routes with supports_messages enabled. Supports client tools (with array/image tool_result and cache_control), Extended Thinking (thinking + output_config.effort), top_k, metadata.user_id, safe anthropic_beta capability flags, and unpriced image/document blocks.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "max_tokens", "messages"],
      properties: {
        model: { type: "string", minLength: 1 },
        max_tokens: { type: "integer", minimum: 1 },
        messages: {
          type: "array",
          minItems: 1,
          items: { type: "object" },
        },
        system: {
          oneOf: [{ type: "string" }, { type: "array", items: { type: "object" } }],
        },
        temperature: { type: "number" },
        top_p: { type: "number" },
        top_k: { type: "integer", minimum: 0 },
        stop_sequences: { type: "array", items: { type: "string" } },
        tools: { type: "array", items: { type: "object" } },
        tool_choice: { type: "object" },
        thinking: { type: "object" },
        output_config: { type: "object" },
        metadata: { type: "object" },
        anthropic_beta: {
          oneOf: [
            { type: "string" },
            { type: "array", items: { type: "string" } },
          ],
          description: "Optional safe capability beta flag(s) forwarded via anthropic-beta (unknown or hosted-tool betas return 501).",
        },
        log_payloads: { type: "boolean" },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "generate_content",
    description:
      "Call Niu's native Gemini GenerateContent endpoint (/v1beta/models/{model}:generateContent) on routes with supports_generate_content enabled. Supports client functionDeclarations, toolConfig, thinkingConfig, responseMimeType/responseSchema, and unpriced inlineData.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "contents"],
      properties: {
        model: { type: "string", minLength: 1 },
        contents: {
          type: "array",
          minItems: 1,
          items: { type: "object" },
        },
        systemInstruction: { type: "object" },
        tools: { type: "array", items: { type: "object" } },
        toolConfig: { type: "object" },
        generationConfig: {
          type: "object",
          properties: {
            maxOutputTokens: { type: "integer", minimum: 1 },
            candidateCount: { type: "integer", enum: [1] },
            temperature: { type: "number" },
            topP: { type: "number" },
            topK: { type: "integer" },
            seed: { type: "integer" },
            presencePenalty: { type: "number" },
            frequencyPenalty: { type: "number" },
            stopSequences: { type: "array", items: { type: "string" } },
            thinkingConfig: { type: "object" },
            responseMimeType: { type: "string", enum: ["text/plain", "application/json"] },
            responseSchema: { type: "object" },
            responseJsonSchema: { type: "object" },
          },
        },
        log_payloads: { type: "boolean" },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "create_systemone",
    description:
      "Call Niu's native TypeSafe / Jev System One endpoint (/v1/systemone) under the decisions protocol. Evaluates named typed questions (noul, choice, score, box, or future native question primitives) against a shared state in a single call so shared input tokens are billed once. Preserves faithful upstream responses without routing structured payloads to ordinary chat sources.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "state", "questions"],
      properties: {
        model: { type: "string", minLength: 1 },
        state: {
          description: "Shared input state (string, JSON object, or JSON array) evaluated across all questions.",
          oneOf: [{ type: "string" }, { type: "object" }, { type: "array" }],
        },
        questions: {
          type: "object",
          minProperties: 1,
          description:
            "Named map of typed question objects ({ type: 'noul' | 'choice' | 'score' | 'box' | string, instructions?, criteria?, ... }). Bare strings are rejected.",
          additionalProperties: {
            type: "object",
            required: ["type"],
            properties: {
              type: { type: "string", minLength: 1 },
              instructions: { type: "string" },
              criteria: {},
            },
          },
        },
        assets: {
          type: "object",
          minProperties: 1,
          description: "Optional named asset map keyed by placeholder referenced in state.",
        },
        extra: {
          type: "object",
          description: "Optional additional native TypeSafe request fields forwarded verbatim.",
        },
        danger_zone_images: {
          oneOf: [{ type: "boolean" }, { type: "string", minLength: 1 }],
          description: "Forwarded as TypeSafe-Danger-Zone-Images when supported upstream.",
        },
        danger_zone_long_context: {
          oneOf: [{ type: "boolean" }, { type: "string", minLength: 1 }],
          description: "Forwarded as TypeSafe-Danger-Zone-Long-Context when supported upstream.",
        },
        log_payloads: { type: "boolean" },
        evaluation: {
          type: "string",
          description:
            "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash.",
        },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "create_embeddings",
    description:
      "Create OpenAI-compatible text embeddings (/v1/embeddings) on Niu routes with embeddings enabled. Requires an explicit model and string or string[] input.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "input"],
      properties: {
        model: { type: "string", minLength: 1 },
        input: {
          oneOf: [
            { type: "string", minLength: 1 },
            { type: "array", minItems: 1, items: { type: "string", minLength: 1 } },
          ],
        },
        encoding_format: { type: "string", enum: ["float", "base64"] },
        dimensions: { type: "integer", minimum: 1 },
        user: { type: "string" },
        log_payloads: { type: "boolean" },
        evaluation: { type: "string", description: "Opt-in evaluation-slug@revision/sample binding. Requires evaluations:read and an exact protocol-bound input hash. Inference remains charged; discover existing attempts after an uncertain response." },
        routing_context: ROUTING_CONTEXT_SCHEMA,
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "create_image",
    description:
      "Generate an image via Niu's OpenAI-compatible /v1/images/generations endpoint using an explicit image-capable model ID from list_models (with capabilities.image_generation === true). Supports both OpenRouter chat-image models (transparently bridged) and direct OpenAI-compatible image routes. Pass output_path to save decoded image bytes to disk cleanly without bloating context.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model", "prompt"],
      properties: {
        model: { type: "string", minLength: 1 },
        prompt: { type: "string", minLength: 1, maxLength: 32000 },
        n: { type: "integer", minimum: 1, maximum: 4 },
        size: {
          type: "string",
          description: "Resolution preset ('0.5K', '1K', '2K', '4K', 'auto') or WxH dimensions such as '1024x1024'.",
        },
        aspect_ratio: {
          type: "string",
          description: "Positive W:H aspect ratio such as '1:1', '16:9', or '9:16'.",
        },
        quality: {
          type: "string",
          enum: ["low", "medium", "high", "auto", "standard", "hd"],
        },
        style: { type: "string", enum: ["vivid", "natural"] },
        response_format: { type: "string", enum: ["b64_json", "url"] },
        output_format: { type: "string", enum: ["png", "jpeg", "webp"] },
        background: { type: "string", enum: ["transparent", "opaque", "auto"] },
        user: { type: "string", maxLength: 512 },
        output_path: {
          type: "string",
          description: "Optional local file path to save the first generated image bytes cleanly.",
        },
        include_base64_image: {
          type: "boolean",
          description: "Include an inline MCP image content block (defaults to true unless output_path is set).",
        },
        log_payloads: { type: "boolean" },
        task_id: { type: "string" },
      },
    },
  },
  {
    name: "list_video_models",
    description:
      "List configured text/multimodal-to-video models accessible to this workspace key, including supported input types, control schemas, output resolutions/ratios, and billing meters.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
  },
  {
    name: "estimate_video",
    description:
      "Estimate effective output dimensions, metered quantity, and customer charge for a video generation request (/v1/video/estimate) without creating a job or reserving funds.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model"],
      properties: {
        model: { type: "string", minLength: 1 },
        prompt: { type: "string" },
        references: {
          type: "array",
          items: { type: "object" },
          description: "Optional media references: {kind: 'image'|'audio'|'video', url, role?} or {asset_id, role?}.",
        },
        content: {
          type: "array",
          items: { type: "object" },
          description: "Raw protocol content array (use either prompt/references or content).",
        },
        duration_seconds: { type: "number" },
        resolution: { type: "string" },
        aspect_ratio: { type: "string" },
        seed: { type: "number" },
        watermark: { type: "boolean" },
        camera_fixed: { type: "boolean" },
        return_last_frame: { type: "boolean" },
        frames_per_second: { type: "number" },
        controls: { type: "object" },
      },
    },
  },
  {
    name: "create_video_job",
    description:
      "Submit a video generation job (/v1/video/jobs). Supports high-level prompt/references/controls or raw content, optional idempotency_key for safe replay, and optional wait=true to poll until completion.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["model"],
      properties: {
        model: { type: "string", minLength: 1 },
        prompt: { type: "string" },
        references: {
          type: "array",
          items: { type: "object" },
          description: "Optional media references: {kind: 'image'|'audio'|'video', url, role?} or {asset_id, role?}.",
        },
        content: {
          type: "array",
          items: { type: "object" },
          description: "Raw protocol content array (use either prompt/references or content).",
        },
        duration_seconds: { type: "number" },
        resolution: { type: "string" },
        aspect_ratio: { type: "string" },
        seed: { type: "number" },
        watermark: { type: "boolean" },
        camera_fixed: { type: "boolean" },
        return_last_frame: { type: "boolean" },
        frames_per_second: { type: "number" },
        controls: { type: "object" },
        idempotency_key: {
          type: "string",
          description: "Optional 1-128 printable ASCII key to safely replay an uncertain text/URL video creation.",
        },
        log_payloads: { type: "boolean" },
        wait: {
          type: "boolean",
          description: "When true, waits for queued/running jobs to finish before returning.",
        },
        timeout_ms: { type: "integer", minimum: 1 },
        interval_ms: { type: "integer", minimum: 1000 },
      },
    },
  },
  {
    name: "list_video_jobs",
    description:
      "List durable workspace video jobs newest-first (/v1/video/jobs) with optional cursor pagination.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        before: { type: "string", description: "Cursor UUID from next_before." },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
    },
  },
  {
    name: "get_video_job",
    description:
      "Read persisted video job state (/v1/video/jobs/{id}). Optionally set refresh=true to poll upstream once, or include_billing / include_timings / include_results to bundle related job details.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
        refresh: { type: "boolean" },
        include_billing: { type: "boolean" },
        include_timings: { type: "boolean" },
        include_results: { type: "boolean" },
      },
    },
  },
  {
    name: "refresh_video_job",
    description:
      "Explicitly refresh one direct-channel video job (/v1/video/jobs/{id}/refresh) from its upstream Provider.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
      },
    },
  },
  {
    name: "wait_for_video_job",
    description:
      "Wait for a video job to reach a terminal state using Niu's safe polling contract (reads persisted state, refreshes initial unknown once, and polls queued/running jobs every interval_ms up to timeout_ms without resubmitting).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
        timeout_ms: { type: "integer", minimum: 1, description: "Overall deadline in ms (default 600000)." },
        interval_ms: { type: "integer", minimum: 1000, description: "Poll interval in ms (default 5000)." },
      },
    },
  },
  {
    name: "get_video_job_billing",
    description:
      "Read saved customer video billing (/v1/video/jobs/{id}/billing), including reservation, estimate, settled usage, and posted charge_nanos.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
      },
    },
  },
  {
    name: "get_video_job_diagnostics",
    description:
      "Read measured gateway video transport timings, lifecycle timestamps (/v1/video/jobs/{id}/timings), and persisted upstream query observations (/v1/video/jobs/{id}/observations).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
        include_timings: { type: "boolean" },
        include_observations: { type: "boolean" },
        after: { type: "string", pattern: "^[0-9a-fA-F]{64}$" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
    },
  },
  {
    name: "get_video_job_results",
    description:
      "Read saved video and last_frame result availability (/v1/video/jobs/{id}/results) without downloading media bytes.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
      },
    },
  },
  {
    name: "download_video_result",
    description:
      "Retrieve a generated video or last_frame (/v1/video/jobs/{id}/results/{kind}, or /refresh when refresh=true). Writes media bytes to output_path (required for kind='video') and returns an inline MCP image block for last_frame when requested.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id", "kind"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
        kind: { type: "string", enum: ["video", "last_frame"] },
        refresh: {
          type: "boolean",
          description: "When true, calls POST .../refresh to fetch fresh output from the original video task.",
        },
        output_path: {
          type: "string",
          description: "Local filesystem path to save the downloaded MP4/WebM/PNG/JPEG file (required for kind='video').",
        },
        include_base64_image: {
          type: "boolean",
          description: "When true for kind='last_frame', also includes an inline MCP image content block.",
        },
      },
    },
  },
  {
    name: "delete_video_results",
    description:
      "Permanently delete locally saved video result references for a job (/v1/video/jobs/{id}/results) while preserving billing and status records.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["id"],
      properties: {
        id: { type: "string", description: "Canonical Niu video job UUID." },
      },
    },
  },
  {
    name: "list_media_capabilities",
    description:
      "Discover authorized model-specific native Provider material and human verification capabilities (/v1/media/capabilities).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {
        model: { type: "string", description: "Optional exact model alias filter." },
      },
    },
  },
  {
    name: "media_asset_groups",
    description:
      "Manage workspace Provider media asset groups (/v1/media/groups): list, create, get, update, delete, or refresh.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["action", "model"],
      properties: {
        action: {
          type: "string",
          enum: ["list", "create", "get", "update", "delete", "refresh"],
        },
        model: { type: "string", minLength: 1 },
        id: { type: "string", description: "Asset group UUID (for get, update, delete, refresh)." },
        name: { type: "string" },
        description: { type: "string" },
        expected_revision: { type: "string" },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
        idempotency_key: { type: "string", description: "Optional canonical UUID for mutations." },
      },
    },
  },
  {
    name: "media_assets",
    description:
      "Manage workspace Provider media assets (/v1/media/assets): list, create, get, rename, delete, or refresh.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["action", "model"],
      properties: {
        action: {
          type: "string",
          enum: ["list", "create", "get", "rename", "delete", "refresh"],
        },
        model: { type: "string", minLength: 1 },
        id: { type: "string", description: "Media asset UUID (for get, rename, delete, refresh)." },
        group_id: { type: "string", description: "Asset group UUID (required for create, optional filter for list)." },
        url: { type: "string", description: "Source URL (required for create)." },
        name: { type: "string" },
        kind: { type: "string", enum: ["image", "video", "audio"] },
        expected_revision: { type: "string" },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
        idempotency_key: { type: "string", description: "Optional canonical UUID for mutations." },
      },
    },
  },
  {
    name: "media_asset_operations",
    description:
      "Inspect, prepare, dispatch, or cancel durable Provider media asset operations (/v1/media/operations).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["action", "model"],
      properties: {
        action: {
          type: "string",
          enum: ["list", "get", "get_by_idempotency", "prepare", "dispatch", "cancel"],
        },
        model: { type: "string", minLength: 1 },
        id: { type: "string", description: "Operation UUID (for get, dispatch, cancel)." },
        idempotency_key: {
          type: "string",
          description: "Canonical non-nil UUID (for get_by_idempotency, prepare, dispatch).",
        },
        operation: {
          type: "object",
          description: "Typed mutation payload for prepare or dispatch.",
        },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
      },
    },
  },
  {
    name: "media_verification_sessions",
    description:
      "Create, list, inspect, refresh, or retrieve the handoff link for upstream human verification sessions (/v1/media/verifications).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["action", "model"],
      properties: {
        action: {
          type: "string",
          enum: ["list", "create", "get", "refresh", "link"],
        },
        model: { type: "string", minLength: 1 },
        id: { type: "string", description: "Verification session UUID (for get, refresh, link)." },
        subject_name: { type: "string" },
        return_url: { type: "string" },
        after: { type: "string" },
        limit: { type: "integer", minimum: 1, maximum: 100 },
        idempotency_key: { type: "string" },
      },
    },
  },
  {
    name: "media_image_ingestions",
    description:
      "Inspect and manage inline image sources (/v1/media/image-sources) and consented image ingestions (/v1/media/image-ingestions).",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["action"],
      properties: {
        action: {
          type: "string",
          enum: [
            "prepare_source",
            "erase_source",
            "list",
            "prepare_consent",
            "get_consent",
            "revoke_consent",
            "dispatch",
            "get_readiness",
            "refresh_readiness",
          ],
        },
        id: { type: "string", description: "Image source UUID or ingestion consent UUID." },
        read_id: { type: "string", description: "Readiness observation UUID (for get_readiness, refresh_readiness)." },
        image: { type: "string", description: "Inline data:image/ URL (for prepare_source)." },
        valid_for_seconds: { type: "integer", minimum: 1, maximum: 900 },
        source_id: { type: "string" },
        group_intent_id: { type: "string" },
        authorization_id: { type: "string" },
        confirm_ingestion: { type: "boolean" },
        before: { type: "string" },
      },
    },
  },
] as const;

export type ToolDefinition = (typeof toolDefinitions)[number];

const TOOL_TOOLSETS: Readonly<Record<string, readonly ToolsetGroup[]>> = {
  connect_guide: ["core"],
  list_profiles: ["core"],
  switch_profile: ["core"],
  inspect_key: ["core"],
  get_credits: ["core"],
  list_models: ["core"],
  list_catalog_models: ["core"],
  create_chat_completion: ["core"],
  compare_models: ["core"],
  list_recent_requests: ["core"],
  get_generation: ["core"],
  list_pools: ["core", "pools"],
  get_pool: ["core", "pools"],
  set_pool: ["core", "pools"],
  preview_pool: ["pools"],
  get_pool_history: ["pools"],
  get_pool_selections: ["pools"],
  create_response: ["native_protocols"],
  create_message: ["native_protocols"],
  generate_content: ["native_protocols"],
  create_systemone: ["native_protocols"],
  create_embeddings: ["native_protocols"],
  create_image: ["native_protocols", "media"],
  list_video_models: ["video"],
  estimate_video: ["video"],
  create_video_job: ["video"],
  list_video_jobs: ["video"],
  get_video_job: ["video"],
  refresh_video_job: ["video"],
  wait_for_video_job: ["video"],
  get_video_job_billing: ["video"],
  get_video_job_diagnostics: ["video"],
  get_video_job_results: ["video"],
  download_video_result: ["video"],
  delete_video_results: ["video"],
  list_media_capabilities: ["media"],
  media_asset_groups: ["media"],
  media_assets: ["media"],
  media_asset_operations: ["media"],
  media_verification_sessions: ["media"],
  media_image_ingestions: ["media"],
  list_evaluations: ["evaluations"],
  get_evaluation: ["evaluations"],
  set_evaluation: ["evaluations"],
  fingerprint_evaluation_request: ["evaluations"],
  list_evaluation_attempts: ["evaluations"],
  list_evaluation_runs: ["evaluations"],
  record_evaluation_run: ["evaluations"],
  get_evaluation_run: ["evaluations"],
  compare_evaluation_runs: ["evaluations"],
  list_event_subscriptions: ["events"],
  get_event_subscription: ["events"],
  set_event_subscription: ["events"],
  get_workspace_incident: ["events"],
  list_workspace_events: ["events"],
  get_event_subscription_history: ["events"],
  get_event_deliveries: ["events"],
  test_event_subscription: ["events"],
};

export function getToolDefinitions(
  toolsets?: readonly ToolsetGroup[],
): readonly ToolDefinition[] {
  const active = new Set<ToolsetGroup>(
    toolsets && toolsets.length > 0 ? toolsets : DEFAULT_TOOLSETS,
  );
  return toolDefinitions.filter((tool) => {
    const groups = TOOL_TOOLSETS[tool.name];
    if (!groups) return active.has("core");
    return groups.some((group) => active.has(group));
  });
}

export const coreToolDefinitions: readonly ToolDefinition[] = getToolDefinitions(DEFAULT_TOOLSETS);
