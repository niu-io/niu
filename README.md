# Niu

[![Release](https://img.shields.io/github/v/release/niu-io/niu?label=release)](https://github.com/niu-io/niu/releases)
[![Qualification CI](https://github.com/niu-io/niu/actions/workflows/ci.yml/badge.svg)](https://github.com/niu-io/niu/actions/workflows/ci.yml)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL_v3-blue.svg)](LICENSING.md)
[![Documentation](https://img.shields.io/badge/docs-niu.io%2Fdocs-0f172a)](https://niu.io/docs/)

**Niu** (牛元) — **The Model Platform for Agents**.

Niu provides model information, request evidence and authorized management capabilities so coding agents can choose and manage models for their tasks. Agents own task completion and quality/cost tradeoffs; Niu provides the controls and evidence, not a guarantee of optimal value.

Start with [Build with Niu](https://niu.io/docs/guides/personal-assistant/). See the [product principles](docs/product/agent-oriented-principles.md) for the agreed direction and authorization boundaries; [native integration contracts](integrations/coding-agents/README.md) describe the qualified host versions and current limits for shipped coding-agent bundles, and [resource events](https://niu.io/docs/events.md) documents workspace event streams and signed webhook subscriptions.

To connect a coding agent to an existing installation, give it this instruction.

```text
Install and configure Niu by following https://niu.io/docs/install.md.
```

The installation contract verifies release identity (`SHA256SUMS` and `SOURCE_COMMIT`) and checks package and deployment availability before installing. The [runnable source example](examples/personal-assistant/README.md) gives the agent a concrete starting point.

This repository is the complete self-hosted monorepo: single-process Rust gateway, workspace and Provider management dashboard, opt-in public model catalog, developer documentation, OpenAPI 3.1 contracts, client SDKs, built-in open-source plugins, and container packaging.

Release acceptance is maintained in the [release checklist](docs/release-checklist.md). Every required check must be GREEN with current-candidate hosted end-to-end evidence before release.

[![Deploy to Render](https://render.com/images/deploy-to-render-button.svg)](https://render.com/deploy?repo=https://github.com/niu-io/niu)

---

## Key Capabilities

- **Three-Plane Single-Process Gateway (`apps/gateway`)**:
  - **Inference Data Plane (`/v1/*`)**: OpenAI-compatible `/v1/models` and `/v1/chat/completions` (streaming SSE and non-streaming) with native Anthropic and AWS Bedrock protocol transformations via pinned LiteLLM Rust modules.
  - **Unified Control Plane (`/api/v1/*`)**: Scope-isolated REST API across account sessions (`/api/v1/auth/*`, `/api/v1/user/*`), customer workspaces (`/api/v1/workspaces/:workspace/*`), model Providers (`/api/v1/providers/*`), and installation administration (`/api/v1/platform/*`).
  - **Public Catalog & Docs (`/models/`, `/docs/`, `/catalog/v1/*`)**: Opt-in public model catalog and embedded developer documentation served directly from the same Rust HTTP listener on port `2555`.
- **Pre-Dispatch Budget Reservations & Durable Accounting**:
  - Commits dispatch intent and bounded workspace budget reservations in PostgreSQL before calling an upstream Provider, then settles token usage and customer charges asynchronously in batched workers.
  - Strictly separates customer-facing workspace charges from confidential Provider purchase rates and platform margins.
- **Encrypted Provider Credentials & Fail-Closed Startup**:
  - Provider API credentials persist in PostgreSQL encrypted with `NIU_VENDOR_ENCRYPTION_KEY` and are never returned by API responses.
  - `niu-gateway --check-encryption` verifies stored credential decryption before cutover or upgrade.
- **Extensible Plugin Architecture (`plugin-api` & `plugin-sdk`)**:
  - Versioned Rust `plugin-api` and `plugin-sdk` supporting built-in open-source plugins (`plugins/hello-echo`, `plugins/request-tagger`, `plugins/webhook-audit`) and manifest-validated external plugins over Unix domain sockets (`/api/plugins/v1/{plugin_id}/…`).
- **Independent Client Access**:
  - Applications and coding agents connect through standard `/v1` model APIs or the TypeScript SDKs (`@niu-io/sdk`, `@niu-io/agent-connect`, `@niu-io/mcp`) without requiring an external agent orchestrator. `niu-mcp` is a local stdio server; the hosted client uses `https://niu.io/v1`.

---

## Quickstart

### 1. Self-Hosted Installation (Docker Compose)

Check the [published releases](https://github.com/niu-io/niu/releases) before installing. The commands below target `ghcr.io/niu-io/niu:v0.4.15` and require the matching release assets and installer. It generates installation and encryption secrets, verifies the deployment templates against the release checksums, pulls the pinned image, starts PostgreSQL, and checks `/readyz`. Keep the generated `.env` private and back up the encryption key separately.

```sh
./scripts/install.sh install --version v0.4.15 --dir /opt/niu
```

For an unreleased checkout, follow the [Compose source build](apps/docs/src/content/docs/deployment/single-container.mdx) instead. Keep port 2555 on a trusted network. Set `NIU_AUTH_PUBLIC_ORIGIN` to your exact HTTPS origin and recreate the gateway before enabling password accounts.

1. Open `/setup` with **one** token from `NIU_ADMIN_TOKENS`. With password sign-in enabled, create the first administrator and select the platform currency. An installation without password sign-in accepts a token at `/setup`. Set the currency under **Settings → General** before publishing prices. The example below uses USD.
2. Connect a **Provider**, add a public Chat model, confirm its purchase offer, publish its customer price under **Standard pricing** and enable the route. Authorize a bounded live probe. This step can incur a Provider charge. Confirm that the model is callable on `/models` and review its price at `/pricing`.
3. Review **Settings → General → Operator and policies** before inviting customers. `/privacy` and `/terms` start as bilingual samples. Confirm the legal names, address and contact for this installation. Publish the reviewed documents or link to your own HTTPS versions. Configure a support page for refund requests.

### 2. Fund a customer and make one request

Every installation uses the same pricing, workspace and ledger workflow. First administrator setup grants the initial organization unlimited credit for self-use. New external customer accounts start prepaid with zero credit limit.

Run the [first-request example](scripts/first-request.py) from the matching source checkout with Python 3. The first command only lists callable public Chat models. Review the price, then supply one exact ID to authorize a paid call. The script prompts privately for one installation token or reads `NIU_INSTALLATION_TOKEN`. The default origin is `http://127.0.0.1:2555`. For a different deployment, pass `--origin` with its trusted HTTPS origin to both commands.

```sh
python3 scripts/first-request.py
printf 'Exact Chat model ID to call once: '
read -r NIU_MODEL
python3 scripts/first-request.py --model "${NIU_MODEL:?Choose a callable Chat model}"
```

The example creates a **First request** customer, default workspace and $1 noncash grant in one transaction. It issues a model-scoped ten-minute key with a $1 admission limit, checks `/v1/models`, calls `/v1/chat/completions` with at most 32 output tokens requested and revokes the key in cleanup. No payment processor is involved. Admission limits apply to the hold. Actual usage determines the final charge and can exceed the estimate.

Use the same inputs and installation identity for retries. The script reuses the customer and key creation identifiers. If the key has already been issued it stops before inference, even if the original reply was lost. Check **Activity** and the customer's **Ledger** for the final outcome. Missing usage can leave a charge unresolved. For further requests create your own scoped key or authorize an agent at `/connect`.

### 3. Upgrade & Rollback

[`scripts/install.sh`](scripts/install.sh) migrates a restored PostgreSQL backup before cutover. `upgrade --require-rollback` stops if the installed gateway cannot verify the upgraded schema and encrypted data. For a schema change, `upgrade --version "$TARGET" --rollback-version "$STANDBY"` requires a distinct digest-pinned standby release that passes those checks. Without either option, an incompatible fallback produces a warning and the upgrade proceeds. Plan a maintenance window and verify both releases against real workloads on an isolated copy. `rollback` rechecks the saved fallback on the live database and preserves newer writes. `rollback --version` selects a different compatible release. See [safe rollback](docs/architecture/container-deployment.md#safe-rollback).

Choose a payload policy in `.env` before upgrading. Set `NIU_REQUEST_PAYLOAD_CAPTURE=disabled` to prevent request and response body capture or `opt-in` to require explicit opt-in. The default can retain sanitized bodies. The installer adds the missing setting to recognized stock 0.4.13–0.4.15 Compose templates. For a custom file, add `NIU_REQUEST_PAYLOAD_CAPTURE: ${NIU_REQUEST_PAYLOAD_CAPTURE:-default}` under `services.niu.environment`. Check `data.payload_capture` at `/api/v1/public/policies` after recreating the gateway. This setting does not delete existing records.

```sh
# Upgrade an existing installation to a pinned release
./scripts/install.sh upgrade --version v0.4.15 --dir /opt/niu

# Choose one rollback target after checking compatibility, then inspect deployment health
./scripts/install.sh rollback --dir /opt/niu
./scripts/install.sh rollback --version v0.4.15 --dir /opt/niu
./scripts/install.sh status --dir /opt/niu
```

### 4. Deploy to Render

The [Render Blueprint](render.yaml) provisions the gateway and a managed PostgreSQL database in your Render workspace. Connect upstream Providers after administrator sign-in; Render generates `NIU_ADMIN_TOKENS` and `NIU_VENDOR_ENCRYPTION_KEY`.

---

## Architecture & Repository Layout

```text
niu/
├── apps/
│   ├── gateway/          # Rust HTTP gateway (/v1, /api/v1, /catalog/v1, /api/plugins/v1, static UI routes)
│   ├── dashboard/        # Workspace, Provider, and platform management UI (React + TypeScript + Vite)
│   ├── catalog/          # Opt-in public model catalog (/models/)
│   └── docs/             # Developer documentation site (/docs/, Astro Starlight)
├── contracts/            # Versioned OpenAPI 3.1 specifications (niu.v1.json) and fixtures
├── crates/
│   ├── storage/          # PostgreSQL persistence, migrations, encrypted credentials, budget reservations
│   ├── media/            # Video & media asset metadata, bounds, and metering helpers
│   ├── metered-cost/     # Exact integer rational media pricing engine
│   ├── payments/         # Payment gateway protocol verification and transport adapters
│   ├── upstream/         # Upstream HTTP transport utilities
│   ├── execution/        # Compatibility vocabulary for imported task records
│   ├── cost/             # Standalone pinned LiteLLM floating-point cost reference (not linked by gateway)
│   ├── benchmark/        # Standalone paired-experiment CLI (retired from gateway runtime)
│   ├── plugin-api/       # Neutral plugin protocol types, capabilities, and hook envelopes
│   └── plugin-sdk/       # Rust SDK for building Niu plugins over Unix domain sockets
├── plugins/              # Built-in open-source plugins (hello-echo, request-tagger, webhook-audit)
├── sdks/
│   ├── javascript/       # @niu-io/sdk client library
│   ├── agent-connect/    # @niu-io/agent-connect browser device-auth & credential persistence helper
│   └── mcp/              # @niu-io/mcp local stdio MCP server (niu-mcp)
├── vendor/litellm-rust/  # Selectively imported, checksum-verified LiteLLM Rust protocol crates
├── branding/             # Shared Niu brand assets, theme tokens, and public header contracts
├── scripts/              # Dev runner, self-hosted installer, OpenAPI checks, and boundary verifiers
└── docs/                 # Product focus, architecture specifications, and release criteria
```

See:
- [Product Focus](docs/product/product-focus.md) for product goals, Provider qualification, and commercial data boundaries.
- [Vendor & Provider Architecture](docs/architecture/vendors.md) for credential encryption (`NIU_VENDOR_ENCRYPTION_KEY`), static-route precedence, and bootstrap semantics.
- [Repository Ownership](docs/architecture/repository-ownership.md) and [Plugin, Cloud & Enterprise Composition](docs/architecture/enterprise-composition.md) for how `niu-io/niu` composes with `niu-io/website` and `niu-io/plugins` in hosted (`niu-io/cloud`) and self-hosted enterprise (`niu-io/enterprise`) distributions.

---

## Local Development

Start the native open-source development stack (isolated local PostgreSQL cluster, Rust gateway, and hot-reloading dashboard, docs, and catalog dev servers — no Docker required):

```sh
pnpm install
pnpm dev
```

Stop the local stack with `Ctrl-C` or `pnpm dev:stop`. The default local member account is `demo@niu.io`; see [`scripts/DEV.md`](scripts/DEV.md) for local URLs, seeded credentials, and log files.

Build and verify the workspace manually (requires Rust `1.98.0+`, Node.js `24+`, and `pnpm` `11+`):

```sh
pnpm build:dashboard
pnpm build:docs
pnpm build:catalog
cargo check --workspace
```

Release versions are synchronized across [`VERSION`](VERSION), [`Cargo.toml`](Cargo.toml), [`package.json`](package.json), and [`compose.yaml`](compose.yaml) via `pnpm version:check` and `pnpm version:set <X.Y.Z> --tag`. The gateway binary reports its version and commit via `niu-gateway --version`.

---

## Contributing & Security

- Please read [`CONTRIBUTING.md`](CONTRIBUTING.md) for development workflows, OpenAPI synchronization, migration immutability rules, and UI guidelines.
- Please review [`SECURITY.md`](SECURITY.md) to report vulnerabilities privately via GitHub Security Advisories.
- Community participation is governed by the [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md).

## License

Niu is released under a dual-licensing model: [AGPL-3.0-only](LICENSE) for the public distribution and a **Niu Commercial License** for deployments requiring different terms. See [`LICENSING.md`](LICENSING.md) for the terms, prior-release coverage, and contribution terms. Selectively reused third-party modules retain their original copyright, license, pinned commit, and SHA-256 checksums in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) and [`vendor/litellm-rust/SOURCE-MANIFEST.json`](vendor/litellm-rust/SOURCE-MANIFEST.json).

Release operators and contributors must follow [Releasing Niu](RELEASING.md), including staging isolation, continuous availability and compatible rollback.
