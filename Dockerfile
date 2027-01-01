# Build the browser UI first; the gateway serves these assets from its existing
# HTTP listener so the product ships as one Niu application container.
FROM node:24-bookworm-slim@sha256:d6aa754f16b3197301076f047b5def2f02ea1dbbc2ca920407d46d7ec7f87b20 AS dashboard
WORKDIR /workspace
RUN corepack enable && corepack prepare pnpm@11.25.0 --activate
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/dashboard/package.json apps/dashboard/package.json
COPY apps/docs/package.json apps/docs/package.json
COPY apps/catalog/package.json apps/catalog/package.json
COPY sdks/agent-connect/package.json sdks/agent-connect/package.json
COPY sdks/javascript/package.json sdks/javascript/package.json
COPY sdks/mcp/package.json sdks/mcp/package.json
RUN pnpm install --frozen-lockfile
COPY scripts/verify-js-licenses.mjs scripts/js-license-inventory.mjs scripts/
RUN node scripts/verify-js-licenses.mjs
COPY apps/dashboard apps/dashboard
COPY apps/docs apps/docs
COPY apps/catalog apps/catalog
COPY sdks/javascript/src sdks/javascript/src
COPY sdks/javascript/tsconfig.json sdks/javascript/tsconfig.json
COPY contracts contracts
COPY branding branding
COPY VERSION VERSION
# The dashboard is a static artifact: release metadata must be present while
# it is built, not only in the running container's environment. A distributor
# may override the source version and provide a verified release date.
ARG VITE_NIU_VERSION
ARG VITE_NIU_RELEASE_DATE
RUN export VITE_NIU_VERSION="${VITE_NIU_VERSION:-$(cat VERSION)}" \
    && pnpm build:dashboard && pnpm build:docs && pnpm build:catalog

FROM rust:1.98-bookworm@sha256:93ce27a88655056a51dbdd8f5f2d7ddc071c7b0070fb288a37b5a285fc83971e AS gateway-build
WORKDIR /workspace
ARG NIU_CORE_GIT_COMMIT
ENV CARGO_BUILD_JOBS=2
COPY Cargo.toml Cargo.lock ./
COPY apps/gateway apps/gateway
# The gateway embeds the tool manifest from this source tree. Older releases
# have the MCP sources but predate the manifest.
COPY sdks/mcp/src sdks/mcp/src
# Cargo resolves all workspace manifests. The historical upgrade build also
# uses this recipe with releases that predate the CLI workspace member.
RUN --mount=type=bind,source=apps,target=/source-apps,readonly \
    if [ -f /source-apps/cli/Cargo.toml ]; then cp -R /source-apps/cli apps/cli; fi
COPY crates crates
COPY plugins plugins
COPY tests/extensions/reference-extension tests/extensions/reference-extension
COPY vendor/litellm-rust vendor/litellm-rust
COPY config config
COPY branding branding
COPY contracts/generated contracts/generated
COPY --from=dashboard /workspace/apps/dashboard/dist apps/dashboard/dist
COPY --from=dashboard /workspace/apps/docs/dist apps/docs/dist
COPY --from=dashboard /workspace/apps/catalog/dist apps/catalog/dist
# Cache third-party compilation artifacts between revisions. Touch workspace
# Rust sources before building so BuildKit layer-cached mtimes can never appear
# older than cached target/*.rlib artifacts from another commit. Copy the
# finished binary outside the cache so the runtime image never depends on cache state.
RUN --mount=type=cache,id=niu-rust-registry,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=niu-rust-target-1-98,target=/workspace/target,sharing=locked \
    find apps/gateway/src crates plugins tests/extensions/reference-extension -type f -name '*.rs' -exec touch {} + \
    && cargo build --release --locked -p niu-gateway \
    && cp target/release/niu-gateway /workspace/niu-gateway

FROM debian:bookworm-slim@sha256:7c7b2c966bc9ee8cedfeef67e0e279108992c77681fa595db4a9d65c06ccc587 AS runtime
ARG NIU_CORE_GIT_COMMIT
LABEL org.opencontainers.image.source="https://github.com/niu-io/niu" \
      org.opencontainers.image.revision="${NIU_CORE_GIT_COMMIT}"
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /app --create-home niu
WORKDIR /app
COPY --from=gateway-build /workspace/niu-gateway /usr/local/bin/niu-gateway
COPY LICENSE /app/licenses/LICENSE
# The upgrade workflow also rebuilds historical MIT releases with this recipe.
# Copy both transition notices when present, preserving the historical license.
RUN --mount=type=bind,source=.,target=/source,ro \
    if [ -f /source/LICENSING.md ] || [ -f /source/NOTICE ]; then \
        cp /source/LICENSING.md /source/NOTICE /app/licenses/; \
    fi
COPY THIRD-PARTY-NOTICES.md /app/licenses/THIRD-PARTY-NOTICES.md
COPY vendor/litellm-rust/LICENSE /app/licenses/litellm-MIT.txt
COPY vendor/litellm-rust/SOURCE-MANIFEST.json /app/licenses/litellm-source-manifest.json
COPY apps/dashboard/licenses/shadcn-ui.txt /app/licenses/shadcn-ui-MIT.txt
COPY --from=gateway-build /workspace/apps/dashboard/dist /app/dashboard
COPY --from=gateway-build /workspace/apps/docs/dist /app/docs
COPY --from=gateway-build /workspace/apps/catalog/dist /app/catalog
ENV NIU_DASHBOARD_DIR=/app/dashboard \
    NIU_DOCS_DIR=/app/docs \
    NIU_CATALOG_DIR=/app/catalog \
    RUST_LOG=info
USER 10001:10001
EXPOSE 2555 10000
ENTRYPOINT ["/usr/local/bin/niu-gateway"]
