import type { GatewayClient } from "./gateway.js";

export const PROFILE_NAME_PATTERN = /^[a-z0-9][a-z0-9._-]{0,39}$/;

export type ProfileSummary = {
  name: string;
  origin: string;
  base_path: string;
  base_url: string;
  active: boolean;
  legacy?: boolean;
};

export type ProfileSource =
  | "env_api_key"
  | "session"
  | "env_profile"
  | "project_local"
  | "global_active"
  | "legacy"
  | "unauthenticated";

export type ProfilesListResult = {
  mode: "profiles" | "static_api_key" | "hosted_pinned" | "base_url_pinned";
  switching_allowed: boolean;
  switching_blocked_reason: string | null;
  active_profile: string | null;
  active_source?: ProfileSource;
  project_profile_file?: string | null;
  active_origin: string | null;
  active_base_url: string | null;
  env_profile_override: string | null;
  profiles: ProfileSummary[];
};

export type SwitchProfileResult = {
  switched: true;
  profile: string;
  origin: string;
  base_path: string;
  base_url: string;
  persisted: boolean;
  note: string;
};

export type ProfileManager = {
  listProfiles(): Promise<ProfilesListResult>;
  switchProfile(profile: string): Promise<SwitchProfileResult>;
};

export const profileToolDefinitions = [
  {
    name: "list_profiles",
    title: "List Niu connection profiles",
    description:
      "List saved Niu connection profiles (such as production and staging), their gateway origins, the active profile, and whether live profile switching is available. Never returns API keys or tokens.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      properties: {},
    },
    annotations: {
      readOnlyHint: true,
      destructiveHint: false,
      idempotentHint: true,
      openWorldHint: false,
    },
  },
  {
    name: "switch_profile",
    title: "Switch active Niu connection profile",
    description:
      "Switch the active Niu environment profile (for example between staging and production) live in this MCP session without restarting or copying API keys. Fails if static NIU_API_KEY is set or if --hosted / NIU_BASE_URL pins a different origin. Never returns API keys or tokens.",
    inputSchema: {
      type: "object",
      additionalProperties: false,
      required: ["profile"],
      properties: {
        profile: {
          type: "string",
          minLength: 1,
          maxLength: 40,
          pattern: "^[a-z0-9][a-z0-9._-]{0,39}$",
          description: "Saved profile name (for example 'production', 'staging', or 'local').",
        },
      },
    },
    annotations: {
      readOnlyHint: false,
      destructiveHint: false,
      idempotentHint: true,
      openWorldHint: false,
    },
  },
] as const;

function parseProfileArgs(
  raw: unknown,
  allowed: readonly string[],
  toolName: string,
): Record<string, unknown> {
  if (raw === undefined || raw === null) return {};
  if (typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error(`${toolName} arguments must be an object`);
  }
  const record = raw as Record<string, unknown>;
  for (const key of Object.keys(record)) {
    if (!allowed.includes(key)) {
      throw new Error(`${toolName} does not accept argument '${key}'`);
    }
  }
  return record;
}

export function assertProfileName(raw: unknown): string {
  if (typeof raw !== "string") {
    throw new Error("profile must be a non-empty string");
  }
  const normalized = raw.trim().toLowerCase();
  if (!normalized || normalized === "." || normalized === ".." || !PROFILE_NAME_PATTERN.test(normalized)) {
    throw new Error(
      "profile must be 1-40 lowercase letters, digits, dots, underscores, or hyphens",
    );
  }
  return normalized;
}

export async function listProfilesPayload(client: GatewayClient): Promise<ProfilesListResult> {
  if (!client.profileManager) {
    const origin = client.baseURL.replace(/\/v1\/?$/, "");
    const authenticated = Boolean(client.apiKey && client.apiKey !== "not-connected" && !client.authError);
    return {
      mode: "static_api_key",
      switching_allowed: false,
      switching_blocked_reason:
        "Profile management is unavailable in static client mode. Start niu-mcp without static NIU_API_KEY and connect environments using `npx @niu-io/agent-connect login` (or `niu-login`).",
      active_profile: null,
      active_source: authenticated ? "env_api_key" : "unauthenticated",
      project_profile_file: null,
      active_origin: origin || null,
      active_base_url: client.baseURL || null,
      env_profile_override: null,
      profiles: [],
    };
  }
  return client.profileManager.listProfiles();
}

export async function callProfileTool(
  client: GatewayClient,
  name: string,
  raw: unknown,
): Promise<unknown> {
  if (name === "list_profiles") {
    parseProfileArgs(raw, [], "list_profiles");
    return listProfilesPayload(client);
  }
  if (name === "switch_profile") {
    const input = parseProfileArgs(raw, ["profile"], "switch_profile");
    const profile = assertProfileName(input.profile);
    if (!client.profileManager) {
      throw new Error(
        "Profile switching is unavailable in static client mode. Start niu-mcp without static NIU_API_KEY and connect environments using niu-login.",
      );
    }
    return client.profileManager.switchProfile(profile);
  }
  throw new Error(`Unknown profile tool: ${name}`);
}
