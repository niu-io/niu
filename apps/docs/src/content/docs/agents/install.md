---
title: "Install and Connect Coding Agents to Niu"
---


Niu supports three connection tracks against any deployment origin (`{ORIGIN}`, such as `https://niu.io` or a self-hosted Niu gateway):

1. **Hosted Streamable HTTP MCP + OAuth 2.1 (Zero-install)**: Point any MCP 2025-03-26 client (Cursor, Claude Desktop, VS Code, Claude Code) at `{ORIGIN}/mcp`. Unauthenticated requests return HTTP `401` with an RFC 9728 `WWW-Authenticate` Bearer challenge pointing at `{ORIGIN}/.well-known/oauth-protected-resource`, triggering OAuth 2.1 + PKCE (`S256`) + RFC 7591 Dynamic Client Registration (with RFC 8252 §7.3 loopback ephemeral port support) automatically. Headless agents can also send `Authorization: Bearer niu_...` (or `x-niu-api-key`) directly, or opt into unauthenticated metadata discovery with `?discovery=public`.
2. **Track 1 (Universal Device-Auth)**: Any coding agent capable of HTTP requests (Cursor, Windsurf, Zed, OpenCode, Claude Code, Codex, DeepSeek Harness, or a custom harness) can connect directly via Niu's browser device-authorization flow (`/connect`), optionally paired with the standalone `@niu-io/mcp` (`niu-mcp`) stdio server.
3. **Track 2 (Native Host Bundles)**: Prepackaged host bundles (`niu-agent-marketplace.tar.gz` and `niu-deepseek-harness.tar.gz`) bundle local `niu-login` and `niu-mcp` runtime helpers with Niu skills.

Always check the active deployment origin selected by the user and verify release identity (`SHA256SUMS` and `SOURCE_COMMIT`) before installation. Release assets for `v0.4.15` are published at `https://github.com/niu-io/niu/releases/tag/v0.4.15`:

- `niu-io-mcp-0.4.15.tgz` — standalone `@niu-io/mcp` stdio server (release `v0.4.15`).
- `niu-agent-marketplace.tar.gz` — native marketplace bundle for Claude Code and Codex.
- `niu-deepseek-harness.tar.gz` — native Cordis bundle for DeepSeek Harness.

### Verify release identity before executing a package

Download the selected archive, `SHA256SUMS`, and `SOURCE_COMMIT` from the same
exact release. Verify the archive and `SOURCE_COMMIT` against their entries in
`SHA256SUMS` using SHA-256; do not execute an archive with a missing or mismatched
entry. Resolve that release's Git tag to its commit (peel an annotated tag), and
require the full commit to equal `SOURCE_COMMIT`. Matching checksums alone do not
prove that a release was built from its named tag.

Inspect the extracted native plugin manifest or npm package version before installation: its version
must match the selected Niu release (`0.4.15`). Preserve the release tag, full source commit, selected archive hash,
and native manifest version in the installation receipt. Stop on an identity
mismatch; do not silently choose a different tag or an unverified source build.
These integrity checks establish consistency, not a signature or independent
trust in the release publisher.

---

## Track 1: Universal Browser Device-Auth (Any Coding Agent)

Browser device authorization lets the human sign in to Niu and approve exact workspace, duration, model-call, protocol, and management-scope boundaries without ever exposing their password or admin cookie to the agent.

### Step 1 — Start authorization (`POST {ORIGIN}/api/v1/auth/agents`)

Request body (`application/json`):

```json
{
  "client_name": "Cursor",
  "capabilities": ["pools:read", "evaluations:read"],
  "task": "Inspect authorized models and preview workspace routing"
}
```

Field contract:

- `client_name` (required): Trimmed printable non-control string, `1..80` characters. Use your actual coding agent host name (for example `"Cursor"`, `"Windsurf"`, `"Claude Code"`, `"Codex"`, `"DeepSeek Harness"`, `"OpenCode"`, or `"Custom Agent"`).
- `capabilities` (optional, default `[]`): Up to 7 unique management scopes from:
  `pools:read`, `pools:write`, `evaluations:read`, `evaluations:write`, `events:read`, `events:write`, `activity:read`.
- `task` (optional): `1..200` printable non-control characters describing the user's goal. Displayed on `/connect` for reviewer context only; it never becomes an authority grant.

Response `201 Created`:

```json
{
  "device_secret": "<64 lowercase hex characters>",
  "user_code": "<12 uppercase hex characters (^[0-9A-F]{12}$)>",
  "verification_uri": "/connect",
  "expires_in": 600,
  "interval": 5
}
```

Never place `device_secret` in any URL, query parameter, git file, or conversation log.

### Step 2 — Direct the user to `/connect`

Construct the browser review URL from `{ORIGIN}` and `verification_uri`:

```text
{ORIGIN}/connect?code={user_code}&workspace={workspace_slug}
```

Include `&workspace={workspace_slug}` whenever you already know the target workspace slug so `/connect` preselects it. On `/connect`, the human can:

- Pick or confirm the **Workspace**
- Choose **Session duration** (`1 hour`, `24 hours`, `7 days`, `30 days` default, `90 days`, `365 days`, or `No expiration (until revoked)`)
- Start with discovery only. To permit charges, enable **Allow billable model calls**, choose specific models or explicitly include all current and future models, then review interfaces under **Customize permissions**.
- Confirm the payer, workspace spending limits and duration. A task description cannot authorize spending.
- Select each requested management permission you approve. Leaving the list empty grants none. Reconfirm after any change to the scope.

### Step 3 — Poll for the token (`POST {ORIGIN}/api/v1/auth/agents/token`)

Poll at `interval` (`5` seconds) until `expires_in` (`600` seconds) elapses:

```json
{
  "device_secret": "<64-hex device_secret>"
}
```

- While waiting: server returns `202 Accepted` (keep waiting at `>= 5s` intervals; polling faster than `interval` returns `429 Too Many Requests`).
- Unknown, denied, expired, consumed, or revoked approval: `401 Unauthorized` — stop polling and inform the user.
- Approved (`200 OK`):

```json
{
  "token": "niu_<64 hex characters>",
  "token_type": "Bearer"
}
```

Persist the credential in owner-only storage (`0700` directory, `0600` file, refusing symlinks and group/world permissions):

- Shared default path (respect `NIU_CREDENTIAL_FILE` when set): `~/.config/niu/credential.json`
- Isolated DeepSeek Harness path: `~/.config/niu/deepseek-harness/credential.json`

JSON credential shape compatible with `niu-mcp`:

```json
{
  "version": 1,
  "origin": "{ORIGIN}",
  "token": "niu_<64 lowercase hex characters>"
}
```

- `version` (required): Must be integer `1`.
- `origin` (required): Exact deployment origin without a trailing slash or path (HTTPS, or loopback HTTP `localhost` / `127.0.0.1` / `[::1]`).
- `base_path` (optional): Sub-path mount prefix matching `^/[A-Za-z0-9_-]+(?:/[A-Za-z0-9_-]+)*$` (omit when Niu is mounted at `/`). When present, `niu-mcp` resolves API requests to `{origin}{base_path}/v1`.
- `token` (required): Issued workspace credential matching `^niu_[0-9a-f]{64}$`.

Verify the new connection immediately with `GET {ORIGIN}/v1/key` and `GET {ORIGIN}/v1/models` (see [Agent capabilities](/docs/agents.md)).

### Optional: Standalone MCP server (`@niu-io/mcp`)

If your agent supports stdio MCP servers and does not already bundle Niu, install directly from npm (or run via `npx -y @niu-io/mcp`):

```sh
npm install --global @niu-io/mcp
```

For airgapped or checksum-pinned installation from GitHub Releases:

```sh
npm install --global https://github.com/niu-io/niu/releases/download/v0.4.15/niu-io-mcp-0.4.15.tgz
```

For hosted Niu (`https://niu.io/v1`): configure command `niu-mcp` with `args: ["--hosted"]`. For any self-hosted or local deployment: omit `--hosted` and pass `NIU_BASE_URL="{ORIGIN}/v1"`. By default `niu-mcp` exposes the lean 16-tool `core` Tier 1 toolset (onboarding, profiles, key/credit inspection, model discovery, Chat, comparison, Gemini and image generation, diagnostics, core routing); opt into additional toolsets (`pools` (alias: `routing`), `native_protocols`, `evaluations`, `events`, `video`, `media`, or `all`) with `NIU_MCP_TOOLSETS` or `--toolsets`. Prefer `NIU_CREDENTIAL_FILE` or `~/.config/niu/credential.json` from `/connect`, or pass a workspace key via `NIU_API_KEY` env without hardcoding secrets in tracked files. See [MCP guide](/docs/guides/mcp/).

---

## Track 2: Native Host Bundles & `niu-login`

For Claude Code, Codex, and DeepSeek Harness:

1. Preserve unrelated plugins, MCP servers, provider settings, and credentials.
2. Download and inspect the matching `v0.4.15` tarball (`niu-agent-marketplace.tar.gz` or `niu-deepseek-harness.tar.gz`) or build from a checked-out repo (`python3 scripts/build-agent-plugin.py` / `python3 scripts/build-deepseek-plugin.py`).
3. Bundled `runtime/connect/bin/niu-login.mjs` automates Track 1 and reloads credentials per operation in `niu-mcp`:

```sh
node runtime/connect/bin/niu-login.mjs \
  --origin "{ORIGIN}" \
  --client "<Claude Code | Codex | DeepSeek Harness>" \
  [--workspace "<workspace-slug>"] \
  [--credentials "<path>"] \
  [--task "<short description>"] \
  [--capability pools:read] \
  [--no-open]
```

**Qualification boundary**: DeepSeek Harness (`niu-deepseek-harness.tar.gz`) targets `0.2.1-rc.5` on local macOS with isolated credential storage (`~/.config/niu/deepseek-harness/credential.json`); do not assume unsupported previews or remote OS equivalence without live verification.

---

## Manual workspace API key fallback

If browser device-auth cannot be opened (e.g. headless CI where an operator already provisioned a workspace key), instruct the user to create a scoped key in `/workspaces/{slug}/keys` and provide `NIU_API_KEY` via private environment configuration, never in chat or committed files.
