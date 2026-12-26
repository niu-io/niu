# Niu for coding agents

Connect Claude Code, Codex, DeepSeek Harness, or any coding agent (Cursor, Windsurf, Zed, OpenCode, or custom harnesses via `/docs/install.md`) to your Niu account for model discovery, bounded model comparisons, workspace routing, and request evidence. You choose the task and review access; the agent retrieves Niu information directly. Model and cost decisions remain with the agent and user.

The package includes native manifests, shared skills, a local MCP runtime and a browser login command. It needs Node with built-in fetch. Invoke `niu-connect` (optionally passing `--client "<HostName>"` and `--workspace <slug>`) after installation: the agent opens Niu login, you match the code, verify the workspace, select a session duration (`1 hour`, `24 hours`, `7 days`, `30 days` (default), `90 days`, `365 days`, or no expiration) and narrow optional management capabilities if desired, and approve. The command stores the granted credential in private local configuration. It verifies key/model access without a paid model request. The bundled MCP server discovers capabilities before login and reloads the credential for each operation, allowing the same session to continue after authorization.

For the Niu 0.4 release line, use the immutable native archives and integrity checks described in [agent installation](/docs/install.md) (`https://niu.io/docs/install.md` for hosted Niu). Confirm release and deployment availability before setup. Source builds remain available for explicitly selected development deployments. The `/connect` approval form defaults to a 30-day workspace connection (configurable between `1 hour`, `24 hours`, `7 days`, `30 days`, `90 days`, `365 days`, and no expiration) with model calls enabled by default. A person may separately approve invocation for selected model names and, under Advanced options, selected model interfaces (`chat`, `responses`, `messages`, `content`, `decisions`, `embeddings`, `video`) and narrowed management scopes. Model calls can incur charges, and that approval does not establish a separate trial budget or limit owner-funded Provider expenses. A budget agreed in conversation is not server enforcement. Inspect `invocation_allowed`, `invocation_protocols`, `allowed_models`, and `management_capabilities` after connection rather than inferring authority from discovery. A task description passed with `--task` is self-reported review context, not a grant. Older deployments may have different authorization semantics; check their contract. This connection does not grant platform administration. Workspace routing policy management (`pools:read`/`pools:write`), task-specific evaluations, and resource-event subscriptions require their explicit read/write capabilities and current approver authority; do not infer them from plugin installation. See the packaged inference, routing, evaluation and event references for evidence and recovery limits. Platform supply management remains separate.

Claude Code uses `.claude-plugin/plugin.json` and `.mcp.json`. Codex uses the portable `plugin.json` and `mcp.json`. These formats are based on the [Claude Code manifest reference](https://code.claude.com/docs/en/plugins-reference) and [OpenAI plugin packaging reference](https://developers.openai.com/plugins/build/plugins). Host compatibility must be tested for the installed version.

To disconnect, revoke the issued key in the Niu workspace API keys page, then remove this plugin through the host. Uninstalling a plugin alone does not revoke its credential. Retain unrelated plugins and settings. Do not publish credentials or copy them into chat.

Build from source with `python3 scripts/build-agent-plugin.py --output /absolute/new/output` from the Niu repository. The build compiles and bundles MCP; the resulting folder can run independently of this checkout. Build and local validation do not publish or install the package.

DeepSeek Harness is also in the first 0.3 integration batch. Its separate native Cordis bundle is built by `scripts/build-deepseek-plugin.py`; see [its contract and qualification boundary](deepseek-harness/README.md). It shares Niu skills/runtime but uses a distinct host credential file. Do not claim its full host workflow qualified from the Claude Code/Codex evidence.

Hosts can filter inherited environment variables. For a custom private credential
location, build with `--credential-file /absolute/private/credential.json` and
pass the same location to login with `--credentials`; the builder configures
the path in both host MCP manifests. The path is configuration, never a token.
Without this option, login and MCP use the shared documented default. Do not
change unrelated host environment or security policies to forward credentials.

## Qualified local connection boundary

The dated 0.3 verification record covers actual macOS browser approval and
same-process management reads for Codex 0.162.0, Claude Code 2.1.316 and
DeepSeek Harness 0.2.1-rc.5. Release archives ship the packaged runtime and
manifests verified against those pinned host versions; they do not claim
compatibility with every host version or operating system. Claude Code tool calls
were driven by a local deterministic Messages fixture; no paid model inference
or real model-quality judgment was used. Its `--bare` test mode omitted plugin
MCP tools from the calling surface; the passing tool-orchestration check used
supported restricted mode and explicit read-only permissions without bypass.

Connection acceptance is distinct from live Provider/task-quality evaluation,
event receiver processing and background agent wake. Follow each workflow's
contract and current grants before acting.
