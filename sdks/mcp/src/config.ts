export const HOSTED_BASE_URL = "https://niu.io/v1";

const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const TASK_ID_PATTERN = /^[!-~]{1,200}$/;

export function readHostedBaseURL(source: string): string {
  const file = JSON.parse(source) as { deployment?: unknown; baseURL?: unknown };
  if (file.deployment !== "niu.io" || file.baseURL !== HOSTED_BASE_URL) {
    throw new Error(`hosted/niu.io.json must pin ${HOSTED_BASE_URL}`);
  }
  return HOSTED_BASE_URL;
}

export type CredentialHeaderMode = "authorization" | "x-niu-api-key";

export type ToolsetGroup =
  | "core"
  | "pools"
  | "native_protocols"
  | "video"
  | "media"
  | "evaluations"
  | "events";

export const ALL_TOOLSET_GROUPS: readonly ToolsetGroup[] = [
  "core",
  "pools",
  "native_protocols",
  "video",
  "media",
  "evaluations",
  "events",
] as const;

export const DEFAULT_TOOLSETS: readonly ToolsetGroup[] = ["core"] as const;

const VALID_TOOLSET_GROUPS = new Set<string>(ALL_TOOLSET_GROUPS);

// Friendly aliases accepted alongside canonical group names (e.g. docs/CLI users
// specifying `routing` for workspace routing policies in the `pools` toolset).
const TOOLSET_ALIASES: Readonly<Record<string, ToolsetGroup>> = {
  routing: "pools",
};

export function parseToolsets(spec: string | undefined): ToolsetGroup[] {
  const trimmed = spec?.trim() ?? "";
  if (trimmed === "") return [...DEFAULT_TOOLSETS];
  const tokens = trimmed
    .split(",")
    .map((part) => part.trim().toLowerCase())
    .filter((part) => part.length > 0);
  if (tokens.length === 0) return [...DEFAULT_TOOLSETS];
  if (tokens.includes("all") || tokens.includes("*")) {
    return [...ALL_TOOLSET_GROUPS];
  }
  const seen = new Set<ToolsetGroup>();
  const resolved: ToolsetGroup[] = [];
  for (const token of tokens) {
    const canonical = TOOLSET_ALIASES[token] ?? token;
    if (!VALID_TOOLSET_GROUPS.has(canonical)) {
      throw new Error(
        `Unknown toolset "${token}". Valid toolsets: ${ALL_TOOLSET_GROUPS.join(", ")} (alias: routing), all`,
      );
    }
    const group = canonical as ToolsetGroup;
    if (!seen.has(group)) {
      seen.add(group);
      resolved.push(group);
    }
  }
  return resolved;
}

export type McpConfig = {
  apiKey: string;
  baseURL: string;
  deployment: "hosted" | "custom";
  keyId?: string;
  credentialHeader: CredentialHeaderMode;
  logPayloads?: boolean;
  taskId?: string;
  toolsets: ToolsetGroup[];
};

export function resolveConfig(
  env: Record<string, string | undefined>,
  args: readonly string[],
  hostedBaseURL = HOSTED_BASE_URL,
): McpConfig {
  let hosted = false;
  let cliToolsets: string | undefined;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i]!;
    if (arg === "--hosted") {
      hosted = true;
      continue;
    }
    if (arg.startsWith("--toolsets=")) {
      cliToolsets = arg.slice("--toolsets=".length);
      if (cliToolsets.trim() === "") {
        throw new Error("--toolsets requires a comma-separated list of toolsets or 'all'");
      }
      continue;
    }
    if (arg === "--toolsets") {
      const next = args[i + 1];
      if (!next || next.startsWith("--")) {
        throw new Error("--toolsets requires a comma-separated list of toolsets or 'all'");
      }
      cliToolsets = next;
      i += 1;
      continue;
    }
    throw new Error(`Unknown option "${arg}". niu-mcp accepts only --hosted and --toolsets=<groups|all>`);
  }
  const toolsets = parseToolsets(cliToolsets ?? env.NIU_MCP_TOOLSETS);
  const apiKey = env.NIU_API_KEY?.trim() ?? "";
  if (apiKey === "") throw new Error("NIU_API_KEY is required");

  const keyIdRaw = env.NIU_KEY_ID?.trim() ?? "";
  if (keyIdRaw !== "" && !UUID_PATTERN.test(keyIdRaw)) {
    throw new Error("NIU_KEY_ID must be a canonical UUID");
  }

  const credHeaderRaw = env.NIU_CREDENTIAL_HEADER?.trim().toLowerCase() ?? "";
  let credentialHeader: CredentialHeaderMode = "authorization";
  if (credHeaderRaw !== "") {
    if (credHeaderRaw !== "authorization" && credHeaderRaw !== "x-niu-api-key") {
      throw new Error("NIU_CREDENTIAL_HEADER must be authorization or x-niu-api-key");
    }
    credentialHeader = credHeaderRaw;
  }

  const logPayloadsRaw = env.NIU_LOG_PAYLOADS?.trim().toLowerCase() ?? "";
  let logPayloads: boolean | undefined;
  if (logPayloadsRaw !== "") {
    if (logPayloadsRaw !== "true" && logPayloadsRaw !== "false") {
      throw new Error("NIU_LOG_PAYLOADS must be true or false");
    }
    logPayloads = logPayloadsRaw === "true";
  }

  const taskIdRaw = env.NIU_TASK_ID?.trim() ?? "";
  if (taskIdRaw !== "" && !TASK_ID_PATTERN.test(taskIdRaw)) {
    throw new Error("NIU_TASK_ID must be 1 to 200 printable ASCII characters");
  }

  const extra = {
    credentialHeader,
    toolsets,
    ...(keyIdRaw !== "" ? { keyId: keyIdRaw } : {}),
    ...(logPayloads !== undefined ? { logPayloads } : {}),
    ...(taskIdRaw !== "" ? { taskId: taskIdRaw } : {}),
  };

  const configured = env.NIU_BASE_URL?.trim() ?? "";
  if (hosted) {
    if (configured !== "" && normalizeBaseURL(configured) !== hostedBaseURL) {
      throw new Error(`--hosted uses ${hostedBaseURL}`);
    }
    return { apiKey, baseURL: hostedBaseURL, deployment: "hosted", ...extra };
  }
  if (configured === "") throw new Error("NIU_BASE_URL is required");
  return { apiKey, baseURL: normalizeBaseURL(configured), deployment: "custom", ...extra };
}

export function normalizeBaseURL(value: string): string {
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    throw new Error("NIU_BASE_URL must be an absolute http(s) URL ending in /v1");
  }
  if (url.username !== "" || url.password !== "") {
    throw new Error("NIU_BASE_URL must not contain credentials");
  }
  if (url.protocol !== "https:" && url.protocol !== "http:") {
    throw new Error("NIU_BASE_URL must use http or https");
  }
  if (url.search !== "" || url.hash !== "") {
    throw new Error("NIU_BASE_URL must not contain a query or fragment");
  }
  const path = url.pathname.replace(/\/+$/, "");
  if (!path.endsWith("/v1")) {
    throw new Error("NIU_BASE_URL must end in /v1");
  }
  url.pathname = path;
  return url.toString().replace(/\/$/, "");
}

export function gatewayOriginBase(baseURL: string): string {
  const normalized = baseURL.replace(/\/+$/, "");
  if (!normalized.endsWith("/v1")) {
    throw new Error("Gateway baseURL must end in /v1");
  }
  return normalized.slice(0, -3);
}
