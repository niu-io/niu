# Single-container deployment

Status: the single-container build includes the Rust gateway and TypeScript dashboard, and versioned releases are published. Complete installation, upgrade and business-flow qualification remains open in the [first-release checklist](../releases/first-release.md). Implementation and release qualification are separate states.

## Default installation

The distribution uses one Niu application container with one public port for inference APIs, the management API, the TypeScript static dashboard, authentication and health endpoints. The gateway also runs background recovery work. PostgreSQL is the persistent data dependency; upstream model services and configured payment or detector integrations remain external services. The Compose profile includes PostgreSQL with a named volume, and the gateway runs embedded migrations at startup. Identity, requests, customer accounting, reservations and recovery have database-backed implementations. Their supported behavior and remaining acceptance requirements are tracked in the release checklist; their presence alone does not qualify the complete business journey.

Users should not need to assemble separate gateway, UI, proxy, and worker services for the initial installation. The container may contain runtime components required by its implementation. Avoid extra operational dependencies until measurements justify them.

## Startup and shutdown

Startup validates configuration, connects to PostgreSQL, applies compatible schema migrations, loads the configuration snapshot and starts background work before becoming ready. Invalid configuration or a missing secret required by saved data must stop startup with a clear error. Configure installation administration explicitly. Enabling the optional built-in demo account with `NIU_DEMO_ACCOUNT_ENABLED=1` requires an explicit `NIU_DEMO_ACCOUNT_PASSWORD` (startup fails without one, and the account remains restricted to a loopback bind or an `https://` authentication origin), and it stays customer-scoped unless `NIU_DEMO_PLATFORM_ADMIN=1` grants that one identity. Production leaves this unset. A fresh production installation does not publish a default account password.

Back up PostgreSQL before upgrading the application image, and record the image digest alongside the backup. The current embedded SQL migrations run transactionally on PostgreSQL. If a migration fails, startup must remain unavailable; the failed migration and its DDL transaction are not recorded as successful. Keep the database intact, correct the blocking migration and retry with a compatible pinned image. Do not point an older application image at a database that has already completed a newer migration unless that downgrade is explicitly supported.

Back up the deployment's configured `NIU_VENDOR_ENCRYPTION_KEY` separately in a private secret store. Restore that same key with the database: a new key, or an obsolete generated setup key, cannot decrypt the saved Provider credentials and startup rejects the configuration. A database backup does not contain this encryption key. Verify restoration in an isolated database before replacing a running deployment. Contain outbound access and recovery polling during verification so restored uncertain operations cannot be replayed unintentionally.

Maintainers can rehearse the pinned-package upgrade and recovery path with:

```sh
NIU_PREVIOUS_IMAGE='registry.example/niu@sha256:<previous-digest>' \
NIU_IMAGE='registry.example/niu@sha256:<candidate-digest>' \
python3 scripts/package-upgrade-smoke.py
```

Use images built from pinned revisions. The smoke script does not build or remove images. It reads the previous package’s successful migration version and preserves scoped records and the issued key’s model access. When migrations are pending, it injects a DDL failure, verifies failed startup without a successful migration record, removes the blocker, and retries the same candidate digest through the latest migration in this checkout. Migration-number gaps are supported. Same-schema packages test replacement and record preservation only, not migration-failure recovery. Temporary containers, network and configuration are removed on exit.

Fixture smoke outcomes provide no acceptance evidence. Qualify installation and upgrade behavior through actual current-input end-to-end execution and independent checks of final saved data and artifacts. A native executable run does not qualify the Linux container, and database restoration alone does not qualify application startup or recovery. Record unverified scope explicitly.

On shutdown, readiness is withdrawn and new work stops before active requests are drained. The shutdown deadline bounds draining; unfinished durable work resumes from PostgreSQL after restart.

The Compose stop grace period is six minutes. Allow 240 seconds for HTTP
drain, then background workers, up to 60 seconds for tracked completion and
diagnostic tasks and 15 seconds for queued accounting writes. After a timeout,
use durable attempt references for reconciliation. Never resubmit uncertain
work to obtain a replacement receipt.

Active text streams renew holds at most once a minute, on upstream activity.
A ten-minute idle window bounds stale reservations. A release returns capacity
without proving nonexecution. Late reported usage uses the original price.
Released credit lots may have been reassigned. When the original allocation
is gone the known credit liability stays pending for reconciliation.

## Storage and health

PostgreSQL is the source of truth for identity, provider configuration, budget reservations, request and attempt records, and the transactional outbox. Local caches may improve request latency but cannot silently become an independent global budget authority.

Liveness describes process health. Readiness checks required dependencies and the active configuration. Health responses must not expose credentials or detailed internal configuration.

## Packaging requirements

Images will use pinned build inputs, run as a non-root user, publish software bill of materials and image digests, and exclude research, development credentials, private source, and local build files. Release compatibility will include core version, schema version, and migration state.

The release workflow builds Linux AMD64 and ARM64 images from the tagged checkout.
Before publishing release assets it independently reads the registry without
credentials, checks each runtime configuration's source labels and content hashes,
and writes `IMAGE_DIGEST` alongside `SOURCE_COMMIT` and `SHA256SUMS`. The installer
uses that digest for installation and upgrades; an unavailable pinned image is a
failure, not permission to substitute another build. This publication gate does
not replace staging acceptance or a fresh installation of the resulting artifact.

Starting with v0.3.1, a missing `IMAGE_DIGEST` stops installation and upgrade.
Releases through v0.3.0 without `IMAGE_DIGEST` retain the legacy image-tag and remote
tagged-source fallback with an explicit warning. The installer never tags an
arbitrary local checkout as a requested release. Legacy fallback does not repair
an existing tag/asset provenance mismatch; publish a new accepted patch instead.

GitHub creates new container packages as private by default. Maintainers must
make the package publicly readable before the anonymous publication gate can
succeed; repository visibility alone is insufficient. See the
[GitHub container registry documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry).

## Safe rollback

Before a rolling upgrade, check both images against an upgraded copy with
`--check-schema`. Exact migration checks can refuse an older image even after
an additive change. If either image is incompatible, drain writers and use a
coordinated maintenance window. Prepare a compatible forward fix before switching.

During upgrade the installer migrates a restored backup. Add
`--require-rollback` to require the installed image to verify both the migrated
schema and the encryption key before cutover. Without either rollback option
the installer warns and continues if this check fails.

If the installed image cannot serve the new schema, choose a separate release.
Set `TARGET` and `STANDBY` to published version tags, then run

```sh
./scripts/install.sh upgrade --dir /opt/niu --version "$TARGET" --rollback-version "$STANDBY"
./scripts/install.sh status --dir /opt/niu
```

The standby must have a published digest distinct from the target and pass
both checks. The installer verifies the resolved Compose image before switching
and compares the running container with Docker's local image ID after readiness.
An override pinning the wrong image blocks the switch. Keep the service image
bound to `NIU_IMAGE`.

`NIU_PREVIOUS_IMAGE` and `NIU_PREVIOUS_BACKUP` describe the original installation.
`NIU_ROLLBACK_IMAGE` and `NIU_ROLLBACK_VERSION` select the standby for
`rollback` and automatic recovery. If startup fails before migration, the
installer can also try the original image after checking the live database.
An automatically recovered upgrade still returns a failure status. Recheck
`status` before resuming traffic. Exercise both releases with real requests
and inspect the resulting ledger on an isolated copy.

The installer verifies the selected rollback image against the live database
before changing the image selection. It never restores a dump in place. Use
`rollback --version` to select a compatible release. Database recovery is a
separate operator decision. Freeze writes, preserve the current database and
transaction logs, recover into a separate database, and reconcile later
authorizations, charges, transfers and provider receipts before switching.
