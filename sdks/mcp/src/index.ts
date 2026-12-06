import { readHostedBaseURL, resolveConfig } from "./config.js";
import type { GatewayFetch } from "./gateway.js";
import type { ProfileManager } from "./profiles.js";
import { dispatch } from "./rpc.js";

export {
  resolveConfig,
  normalizeBaseURL,
  gatewayOriginBase,
  parseToolsets,
  ALL_TOOLSET_GROUPS,
  DEFAULT_TOOLSETS,
  HOSTED_BASE_URL,
  type McpConfig,
  type CredentialHeaderMode,
  type ToolsetGroup,
} from "./config.js";
export {
  GatewayError,
  getCredits,
  getPublicBranding,
  type GatewayClient,
  type GatewayFetch,
  type GatewayResponse,
  type GatewayHeaders,
  type RoutingContext,
} from "./gateway.js";
export {
  formatNanosToDecimal,
  formatCreditsPayload,
  augmentModelsPricing,
  augmentGenerationPayload,
  formatCustomerCharge,
} from "./formatting.js";
export { dispatch, MCP_SERVER_VERSION } from "./rpc.js";
export {
  callTool,
  toolDefinitions,
  coreToolDefinitions,
  getToolDefinitions,
  type ToolDefinition,
  type ToolResult,
  type ToolContentItem,
} from "./tools.js";
export {
  callProfileTool,
  listProfilesPayload,
  profileToolDefinitions,
  PROFILE_NAME_PATTERN,
  type ProfileManager,
  type ProfileSource,
  type ProfileSummary,
  type ProfilesListResult,
  type SwitchProfileResult,
} from "./profiles.js";
export { readResource, resourceDefinitions, resourceTemplates } from "./resources.js";
export { getPrompt, promptDefinitions } from "./prompts.js";

export async function start(
  args: readonly string[],
  env: Record<string, string | undefined>,
  io: {
    hostedSource: string;
    resolveEnvironment?: () => Promise<Record<string, string | undefined>>;
    profileManager?: ProfileManager;
    lines: AsyncIterable<string>;
    write(line: string): void;
    fetch: GatewayFetch;
    prepareSigningSecret?: (baseURL: string, credential: string, subscription: string) => Promise<(secret: string) => Promise<string>>;
    writeBinaryFile?: (path: string, bytes: Uint8Array) => Promise<string>;
  },
): Promise<void> {
  const config = resolveConfig(env, args, readHostedBaseURL(io.hostedSource));
  const client = {
    baseURL: config.baseURL,
    apiKey: config.apiKey,
    keyId: config.keyId,
    credentialHeader: config.credentialHeader,
    logPayloads: config.logPayloads,
    taskId: config.taskId,
    toolsets: config.toolsets,
    fetch: io.fetch,
    writeBinaryFile: io.writeBinaryFile,
    prepareSigningSecret: io.prepareSigningSecret,
    profileManager: io.profileManager,
  };
  const maxConcurrency = 16;
  const inFlight = new Set<Promise<void>>();
  for await (const line of io.lines) {
    if (line.trim() === "") continue;
    while (inFlight.size >= maxConcurrency) {
      await Promise.race(inFlight);
    }
    const task = (async () => {
      let active: typeof client & { authError?: string } = client;
      if (io.resolveEnvironment) {
        try {
          const latest = resolveConfig(await io.resolveEnvironment(), args, readHostedBaseURL(io.hostedSource));
          active = {
            ...client,
            baseURL: latest.baseURL,
            apiKey: latest.apiKey,
            keyId: latest.keyId,
            credentialHeader: latest.credentialHeader,
            logPayloads: latest.logPayloads,
            taskId: latest.taskId,
            toolsets: latest.toolsets,
            authError: undefined,
          };
        } catch (err) {
          const cause =
            err instanceof Error && err.message.trim() !== ""
              ? err.message.trim()
              : "No valid Niu credentials are configured.";
          const alreadyGuided =
            cause.includes("connect_guide") &&
            (cause.includes("niu-login") || cause.includes("@niu-io/agent-connect"));
          const message = alreadyGuided
            ? cause
            : `${cause} Run \`npx @niu-io/agent-connect login\` (or \`niu-login\`), or call the \`connect_guide\` tool for setup instructions.`;
          // Keep protocol discovery, connect_guide, and local profile management available before login,
          // while preserving the real underlying cause when an authenticated tool is invoked.
          active = {
            ...client,
            authError: cause,
            fetch: async () => {
              throw new Error(message);
            },
          };
        }
      }
      return dispatch(active, line);
    })()
      .then((response) => {
        if (response !== null) io.write(response);
      })
      .finally(() => {
        inFlight.delete(task);
      });
    inFlight.add(task);
  }
  if (inFlight.size > 0) {
    await Promise.all(inFlight);
  }
}
