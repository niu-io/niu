# @niu-io/agent-connect

Niu Agent Connect provides the browser-approval login command (`niu-login`) for
Niu 0.3 coding agents alongside prototype connectors (`aider route` and legacy
`claude collect`).

## Browser login (`niu-login`) and environment profiles (`niu-profile`)

`niu-login` completes the Niu `/connect` device-authorization flow and saves the granted credential to a private owner-only (`0600`) profile file so you connect once per environment and never copy/paste API keys again:

- Profiles are stored under `<dir>/profiles/<name>.json` alongside `<dir>/active-profile` and a synced `<dir>/credential.json` (where `<dir>` defaults to `~/.config/niu`, or `dirname(NIU_CREDENTIAL_FILE)` / `dirname(--credentials)`).
- Pass `--profile <name>` explicitly, or let `niu-login` assign a default (`production` for `https://niu.io`, `staging` for `staging.*` origins, `local` for loopback origins, or the sanitized hostname).
- Pass `--local` (or `--project`) with `niu-login` or `niu-profile use <name>` to write only the non-secret profile name to `.niu-profile` in the current repository without changing your global active profile (profile resolution precedence: `NIU_PROFILE` env → `.niu-profile` / `.niu/profile` upward from `cwd` → global `active-profile`).
- Pass `--no-activate` to store an additional profile without changing the active environment.
- Manage saved profiles anytime without printing tokens (also runnable via `npx @niu-io/agent-connect login` / `npx @niu-io/agent-connect profile`):
  - `niu-profile list` (or `niu-login --list`)
  - `niu-profile current`
  - `niu-profile use <name> [--local|--project]` (or `niu-login --use <name> [--local|--project]`) — switches the global active profile (or pins `.niu-profile` when `--local` is passed)
  - `niu-profile remove <name>` (or `niu-login --remove <name>`)

See [Niu agent installation](https://niu.io/docs/install.md) for the full coding-agent setup contract.

## Aider route prototype

Aider documents an OpenAI-compatible endpoint and API key configuration. The
connector launches Aider with the selected Niu gateway URL, a workspace-scoped
Niu key, and one selected model alias for the main, weak, and editor model. The
key is read from `NIU_API_KEY` or a hidden terminal prompt, then passed only in
the child process environment. It is not written to agent configuration or
command arguments. The launcher accepts only the end-to-end verified Aider
version 0.86.2.

The route pins the gateway URL and selected alias, ignores Aider configuration
and `.env` files for that run, and rejects command-line options that can change
the route, model, or key. Pass other desired Aider options after `--`. Chat
and input history remain on this device in the user's private Niu Agent
Connect data directory, outside the working repository; the connector does not upload it.

```sh
pnpm --filter @niu-io/agent-connect build
node sdks/agent-connect/bin/niu-agent-connect.mjs aider route \
  --gateway https://niu.example/v1 \
  --model <workspace-model-alias>
```

The command prompts for the one-time key without echoing it. Add optional Aider
arguments after `--`.

This mode uses the provider account configured in Niu. It does not preserve an
Aider or model-provider subscription. Agent tool calls, retries, validation,
and accepted outcomes are not captured by the route connector; Niu's gateway
request activity remains the source for routed model requests.

## Claude Code collection prototype (legacy pre-0.3 compatibility boundary)

> **Niu 0.3 compatibility notice:** `claude collect` posts sanitized OTLP records
> to the legacy `/admin/v1/organizations/{organization}/projects/{project}/executions`
> ingestion endpoint, which is **not exposed by Niu 0.3 gateways** and returns
> HTTP 404. Do not use `claude collect` against a Niu 0.3 deployment. For Niu 0.3
> coding-agent integration with Claude Code, Codex, or DeepSeek Harness, use
> `niu-login` with `@niu-io/mcp` or the native plugin archives documented at
> [https://niu.io/docs/install.md](https://niu.io/docs/install.md).

Claude Code documents opt-in OpenTelemetry logs for request and tool metadata.
The connector starts a loopback-only OTLP/HTTP JSON receiver for the wrapped
Claude Code process, sanitizes logs into immutable event records, and forwards
them with a workspace-scoped activity key. Failed delivery is queued
locally with private file permissions and retried on the next run. The Niu key
is not passed to Claude Code or written to disk.

The wrapper enables telemetry only for that process, sends logs to the local
receiver, disables traces and metrics, and explicitly keeps prompt, assistant,
tool, and raw API content logging off. Claude Code keeps its current provider
sign-in, route, and payer. Records are external partial evidence: usage and cost
are agent-reported estimates, and events are not joined to Niu Gateway attempts
or treated as accepted task outcomes. The dashboard can issue, list, and revoke
the scoped collector key. There is no automatic restore flow because the
wrapper does not modify Claude Code's saved configuration.

The connector accepts only Claude Code 2.1.211, the version verified for this
prototype. Other versions are rejected before the activity key is requested.
The package is currently available from a source checkout, not a public package
registry.

See the official [Claude Code Monitoring documentation](https://code.claude.com/docs/en/monitoring-usage)
for telemetry configuration, event attributes, content controls, and version
requirements.
