#!/usr/bin/env bash
# Niu Self-Hosted Installer & Upgrade Manager
# Supports: install, upgrade, rollback, status
set -euo pipefail

DEFAULT_VERSION="v0.4.15"
DEFAULT_DIR="${NIU_INSTALL_DIR:-/opt/niu}"
DEFAULT_PORT="${NIU_HOST_PORT:-2555}"
IMAGE_REPO="ghcr.io/niu-io/niu"
GITHUB_REPO_RAW="${NIU_GITHUB_RAW_URL:-https://raw.githubusercontent.com/niu-io/niu}"
GITHUB_RELEASES_URL="${NIU_RELEASES_URL:-https://github.com/niu-io/niu/releases/download}"

usage() {
  cat <<EOF
Usage:
  install.sh <command> [options]

Commands:
  install     Initialize configuration, secrets, and start Niu
  upgrade     Back up PostgreSQL, verify encryption, and upgrade Niu to a target version (with schema-checked rollback)
  rollback    Switch to the saved or requested image after read-only schema and encryption checks
  status      Show installed version, container state, and gateway readiness

Options:
  --version <vX.Y.Z>   Target release for install/upgrade (default: ${DEFAULT_VERSION}) or verified rollback image
  --dir <path>         Installation directory (default: /opt/niu, or current directory if compose.yaml with .env or VERSION exists)
  --port <port>        Host port to bind (default: 2555)
  --require-rollback   Upgrade only if the rollback image verifies the migrated backup
  --rollback-version <vX.Y.Z>
                       Prepare a distinct pinned standby for upgrade. Implies --require-rollback
  --keep-data          Retained for compatibility. Rollback always preserves the database.
  --help               Show this help message
EOF
}

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "error: required command '$1' is not installed." >&2
    exit 1
  fi
}

require_docker_compose() {
  docker compose version >/dev/null 2>&1 || {
    echo "error: 'docker compose' plugin is required." >&2
    exit 1
  }
}

random_secret() {
  local bytes="${1:-32}"
  if command -v openssl >/dev/null 2>&1; then
    local raw_bytes=$(( bytes * 2 ))
    local secret
    secret="$(openssl rand -base64 "$raw_bytes" | tr -d '\n/+=')"
    printf '%s' "${secret:0:$bytes}"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c "import secrets, sys; n = int(sys.argv[1]); print(secrets.token_urlsafe(n)[:n], end='')" "$bytes"
  else
    local secret="" chunk
    while (( ${#secret} < bytes )); do
      chunk="$(dd if=/dev/urandom bs=256 count=1 2>/dev/null | LC_ALL=C tr -dc 'A-Za-z0-9')"
      secret+="$chunk"
    done
    printf '%s' "${secret:0:$bytes}"
  fi
}

normalize_tag() {
  local raw="$1"
  if [[ "$raw" != v* ]]; then
    raw="v${raw}"
  fi
  if [[ ! "$raw" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
    echo "error: version must be a semantic version tag like v0.2.0 (got '$1')" >&2
    exit 1
  fi
  printf '%s' "$raw"
}

resolve_install_dir() {
  local requested="$1"
  if [[ -n "$requested" ]]; then
    printf '%s' "$requested"
  elif [[ -f "./compose.yaml" && ( -f "./.env" || -f "./VERSION" ) ]]; then
    printf '%s' "$(pwd)"
  else
    printf '%s' "$DEFAULT_DIR"
  fi
}

sha256_file() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
  else
    echo "error: required SHA-256 tool ('sha256sum', 'shasum', or 'openssl') is not installed." >&2
    return 1
  fi
}

lookup_sha256() {
  local sums_file="$1"
  local asset_name="$2"
  local expected
  if ! expected="$(awk -v target="$asset_name" '
    NF >= 2 {
      hash = tolower($1)
      name = $2
      sub(/^\*/, "", name)
      if (name == target) {
        print hash
        found = 1
        exit 0
      }
    }
    END { if (!found) exit 1 }
  ' "$sums_file")"; then
    echo "error: SHA256SUMS does not contain an entry for '${asset_name}'." >&2
    return 1
  fi
  if [[ ! "$expected" =~ ^[0-9a-f]{64}$ ]]; then
    echo "error: invalid SHA-256 checksum for '${asset_name}' in SHA256SUMS." >&2
    return 1
  fi
  printf '%s' "$expected"
}

download_atomic() {
  local url="$1"
  local dest="$2"
  local expected_sha="${3:-}"
  local dest_dir tmp actual_sha
  dest_dir="$(dirname "$dest")"
  tmp="$(mktemp "${dest_dir}/.$(basename "$dest").tmp.XXXXXXXX")"
  if ! curl --fail --silent --show-error --location "$url" -o "$tmp"; then
    rm -f "$tmp"
    return 1
  fi
  if [[ -n "$expected_sha" ]]; then
    if ! actual_sha="$(sha256_file "$tmp")"; then
      rm -f "$tmp"
      return 1
    fi
    if [[ "$actual_sha" != "$expected_sha" ]]; then
      echo "error: SHA-256 mismatch for $(basename "$dest") (expected ${expected_sha}, got ${actual_sha})." >&2
      rm -f "$tmp"
      return 1
    fi
  fi
  # The non-root gateway reads public template files through bind mounts.
  chmod 644 "$tmp"
  mv "$tmp" "$dest"
}

set_env_var() {
  local file="$1"
  local key="$2"
  local value="$3"
  if [[ -f "$file" ]] && grep -q "^${key}=" "$file"; then
    local tmp="${file}.tmp.$$"
    (
      umask 077
      KEY="$key" VAL="$value" awk 'BEGIN{FS=OFS="="} $1==ENVIRON["KEY"] {$0=ENVIRON["KEY"]"="ENVIRON["VAL"]} {print}' "$file" >"$tmp"
    )
    chmod 600 "$tmp"
    mv "$tmp" "$file"
  else
    printf '%s=%s\n' "$key" "$value" >>"$file"
    chmod 600 "$file"
  fi
}

get_env_var() {
  local file="$1"
  local key="$2"
  if [[ -f "$file" ]]; then
    grep "^${key}=" "$file" | tail -n 1 | cut -d'=' -f2- || true
  fi
}

# Older installations retain their original Compose file across upgrades.
# Only add the missing forwarding line to byte-identical public templates.
ensure_capture_policy() (
  cd "$1"
  local tmp requested effective
  if [[ ! -L compose.yaml ]]; then
    case "$(sha256_file compose.yaml)" in
      fa982b19ece1bbc794469f4944ddb678c73d47d7cc7bdb8668289d72b3049078|\
      7443b53aa976e90526ad965b169ec31f10d5bc5f0178d64837e2e25aec7e42ac|\
      ad0b1dd7db78ddfdf3844c4a295d8577606e05c578b227367ad17c1c956d7a1d)
        tmp="$(mktemp ./compose.yaml.XXXXXXXX)"
        trap 'rm -f "$tmp"' EXIT
        cp -p compose.yaml "$tmp"
        awk '{print} /^      NIU_CONFIG_FILE:/ {
          print "      NIU_REQUEST_PAYLOAD_CAPTURE: ${NIU_REQUEST_PAYLOAD_CAPTURE:-default}"
        }' compose.yaml >"$tmp"
        mv "$tmp" compose.yaml
        echo "Updated the stock Compose template to forward the payload capture setting."
        ;;
    esac
  fi
  # Check the resolved service, including overrides. Never print the rendered
  # config or the interpolation environment. Both can contain credentials.
  requested="$(docker compose --env-file .env config --environment |
    awk '/^NIU_REQUEST_PAYLOAD_CAPTURE=/ {sub(/^[^=]*=/, ""); print}')"
  effective="$(docker compose --env-file .env config niu | awk '
    /^  [^ ]/ {niu = ($0 == "  niu:")}
    niu && /^    [^ ]/ {env = ($0 == "    environment:")}
    niu && env && /^      NIU_REQUEST_PAYLOAD_CAPTURE:/ {
      sub(/^      NIU_REQUEST_PAYLOAD_CAPTURE: */, "")
      gsub(/^"|"$/, "")
      print
    }')"
  if [[ -n "$requested" && "$effective" != "$requested" ]]; then
    echo 'error: the niu service does not forward NIU_REQUEST_PAYLOAD_CAPTURE. Check your Compose environment and overrides before starting.' >&2
    exit 1
  elif [[ -z "$effective" ]]; then
    echo 'warning: this Compose service omits NIU_REQUEST_PAYLOAD_CAPTURE. Eligible bodies can be retained by default.' >&2
  fi
)

wait_for_ready() {
  local port="$1"
  local timeout_secs="${2:-60}"
  local url="http://127.0.0.1:${port}/readyz"
  local elapsed=0
  echo "Waiting for Niu gateway readiness at ${url} ..."
  while (( elapsed < timeout_secs )); do
    if curl --fail --silent --max-time 2 "$url" >/dev/null 2>&1; then
      echo "Niu gateway is healthy and ready."
      return 0
    fi
    sleep 2
    elapsed=$(( elapsed + 2 ))
  done
  return 1
}

ensure_files() {
  local dir="$1"
  local tag="$2"
  mkdir -p "${dir}/config" "${dir}/backups"

  local need_compose=0
  local need_config=0
  [[ ! -f "${dir}/compose.yaml" ]] && need_compose=1
  [[ ! -f "${dir}/config/niu.example.toml" ]] && need_config=1

  if (( need_compose == 0 && need_config == 0 )); then
    return 0
  fi

  local sums_file status expected_sha
  sums_file="$(mktemp)"
  if ! status="$(curl --silent --show-error --location --output "$sums_file" --write-out '%{http_code}' \
    "${GITHUB_RELEASES_URL}/${tag}/SHA256SUMS")"; then
    rm -f "$sums_file"
    return 1
  fi

  if [[ "$status" == 200 ]]; then
    if (( need_compose == 1 )); then
      if ! expected_sha="$(lookup_sha256 "$sums_file" "compose.yaml")"; then
        rm -f "$sums_file"
        return 1
      fi
      if ! download_atomic "${GITHUB_RELEASES_URL}/${tag}/compose.yaml" "${dir}/compose.yaml" "$expected_sha"; then
        rm -f "$sums_file"
        return 1
      fi
    fi
    if (( need_config == 1 )); then
      if ! expected_sha="$(lookup_sha256 "$sums_file" "niu.example.toml")"; then
        rm -f "$sums_file"
        return 1
      fi
      if ! download_atomic "${GITHUB_RELEASES_URL}/${tag}/niu.example.toml" "${dir}/config/niu.example.toml" "$expected_sha"; then
        rm -f "$sums_file"
        return 1
      fi
    fi
    rm -f "$sums_file"
  elif [[ "$status" == 404 ]]; then
    rm -f "$sums_file"
    if [[ ! "$tag" =~ ^v0\.([012]\.[0-9]+|3\.0)(-[0-9A-Za-z.-]+)?$ ]]; then
      echo "error: release ${tag} requires a published SHA256SUMS manifest." >&2
      return 1
    fi
    if (( need_compose == 1 )); then
      download_atomic "${GITHUB_REPO_RAW}/${tag}/compose.yaml" "${dir}/compose.yaml"
    fi
    if (( need_config == 1 )); then
      download_atomic "${GITHUB_REPO_RAW}/${tag}/config/niu.example.toml" "${dir}/config/niu.example.toml"
    fi
  else
    rm -f "$sums_file"
    echo "error: cannot read release SHA256SUMS manifest (HTTP ${status})." >&2
    return 1
  fi
}

prepare_image() {
  local dir="$1"
  local tag="$2"
  local target_image="$3"

  if docker image inspect "$target_image" >/dev/null 2>&1; then
    return 0
  fi
  if docker pull "$target_image" >/dev/null 2>&1; then
    return 0
  fi
  if [[ "$target_image" == *@sha256:* ]]; then
    echo "error: the published image ${target_image} is unavailable; refusing to substitute a source build." >&2
    return 1
  fi
  # Legacy releases lack IMAGE_DIGEST. Never label arbitrary local source as the
  # requested release, even when the install directory is a Git checkout.
  echo "Building ${target_image} from release archive ${tag} ..."
  docker build -t "$target_image" "https://github.com/niu-io/niu.git#${tag}"
}

release_image() {
  local tag="$1"
  local manifest status image
  manifest="$(mktemp)"
  if ! status="$(curl --silent --show-error --location --output "$manifest" --write-out '%{http_code}' \
    "${GITHUB_RELEASES_URL}/${tag}/IMAGE_DIGEST")"; then
    rm -f "$manifest"
    return 1
  fi
  if [[ "$status" == 200 ]]; then
    image="$(cat "$manifest")"
    rm -f "$manifest"
    if [[ ! "$image" =~ ^ghcr\.io/niu-io/niu@sha256:[0-9a-f]{64}$ ]]; then
      echo "error: invalid release image manifest." >&2
      return 1
    fi
    printf '%s' "$image"
  elif [[ "$status" == 404 ]]; then
    rm -f "$manifest"
    # v0.3.1 introduced digest-pinned releases.
    if [[ ! "$tag" =~ ^v0\.([012]\.[0-9]+|3\.0)(-[0-9A-Za-z.-]+)?$ ]]; then
      echo "error: release ${tag} requires a published IMAGE_DIGEST." >&2
      return 1
    fi
    echo "Release ${tag} has no pinned image manifest; using the legacy tag/source-build path." >&2
    printf '%s:%s' "$IMAGE_REPO" "$tag"
  else
    rm -f "$manifest"
    echo "error: cannot read the release image manifest (HTTP ${status})." >&2
    return 1
  fi
}

# A local override can hard-code a different image even when NIU_IMAGE is set.
# Only read the image field. Rendered configuration also contains secrets.
verify_compose_image() (
  local env_file="$1" image="$2" effective
  cd "$(dirname "$env_file")" || return 1
  effective="$(NIU_IMAGE="$image" docker compose --env-file "$env_file" config niu | awk '
    /^  [^ ]/ {niu = ($0 == "  niu:")}
    niu && /^    image:/ {
      sub(/^    image: */, "")
      gsub(/^"|"$/, "")
      print
    }')" || return 1
  if [[ -z "$image" || "$effective" != "$image" ]]; then
    echo "error: Compose does not select the requested niu image. Check the service image and Compose overrides." >&2
    return 1
  fi
)

# A healthy port can still belong to the previous gateway. Check the running
# container against Docker's local identity for the selected image as well.
verify_running_image() (
  local env_file="$1" image="$2" container expected actual
  cd "$(dirname "$env_file")" || return 1
  container="$(NIU_IMAGE="$image" docker compose --env-file "$env_file" ps -q niu)" || return 1
  expected="$(docker image inspect --format '{{.Id}}' "$image")" || return 1
  if [[ -z "$container" || "$container" == *$'\n'* || -z "$expected" ]]; then
    echo "error: cannot identify one running niu container." >&2
    return 1
  fi
  actual="$(docker inspect --type container --format '{{.Image}} {{.State.Running}}' "$container")" || return 1
  if [[ "$actual" != "$expected true" ]]; then
    echo "error: the running niu container does not match the configured image." >&2
    return 1
  fi
)

cmd_install() {
  local dir="$1"
  local tag="$2"
  local port="$3"

  require_cmd docker
  require_docker_compose
  require_cmd curl

  local target_image
  target_image="$(release_image "$tag")"

  ensure_files "$dir" "$tag"
  dir="$(cd "$dir" && pwd)"
  local env_file="${dir}/.env"
  touch "$env_file"
  chmod 600 "$env_file"

  if [[ -z "$(get_env_var "$env_file" POSTGRES_PASSWORD)" ]]; then
    set_env_var "$env_file" POSTGRES_PASSWORD "$(random_secret 32)"
  fi
  if [[ -z "$(get_env_var "$env_file" NIU_ADMIN_TOKENS)" ]]; then
    set_env_var "$env_file" NIU_ADMIN_TOKENS "niu_admin_$(random_secret 40)"
  fi
  if [[ -z "$(get_env_var "$env_file" NIU_VENDOR_ENCRYPTION_KEY)" ]]; then
    set_env_var "$env_file" NIU_VENDOR_ENCRYPTION_KEY "$(random_secret 48)"
  fi
  if [[ -z "$(get_env_var "$env_file" OPENROUTER_API_KEY)" ]]; then
    set_env_var "$env_file" OPENROUTER_API_KEY "${OPENROUTER_API_KEY:-sk-or-v1-replace-me}"
  fi

  set_env_var "$env_file" NIU_HOST_PORT "$port"
  set_env_var "$env_file" NIU_VERSION "$tag"
  set_env_var "$env_file" NIU_IMAGE "$target_image"

  verify_compose_image "$env_file" "$target_image"
  ensure_capture_policy "$dir"
  echo "Installing Niu ${tag} in ${dir} ..."
  prepare_image "$dir" "$tag" "$target_image"
  if ! start_gateway_image "$dir" "$env_file" "$target_image" "$port"; then
    echo "error: Niu did not start with the selected image. Check logs with: docker compose -f ${dir}/compose.yaml logs niu" >&2
    exit 1
  fi

  echo ""
  echo "Niu ${tag} is running at http://127.0.0.1:${port}"
  echo "  Dashboard:      http://127.0.0.1:${port}/workspaces/default/"
  echo "  Setup Console:  http://127.0.0.1:${port}/setup"
  echo "  Model Catalog:  http://127.0.0.1:${port}/models/"
  echo "  Documentation:  http://127.0.0.1:${port}/docs/"
  if [[ -z "$(get_env_var "$env_file" NIU_AUTH_PUBLIC_ORIGIN)" && -z "${NIU_AUTH_PUBLIC_ORIGIN:-}" ]]; then
    echo "  For local token setup, use one NIU_ADMIN_TOKENS value at /setup."
    echo "  For password accounts, set NIU_AUTH_PUBLIC_ORIGIN to the trusted HTTPS origin and recreate the gateway."
  fi
}

# Verification is read-only for both the migrated backup and the live database.
# Pass the inspection URL by environment name only. Never print the secret.
verify_rollback_image() {
  local env_file="$1" image="$2"
  shift 2
  verify_compose_image "$env_file" "$image" || return 1
  NIU_IMAGE="$image" docker compose --env-file "$env_file" run --rm --no-deps "$@" niu --check-schema &&
    NIU_IMAGE="$image" docker compose --env-file "$env_file" run --rm --no-deps "$@" niu --check-encryption
}

# Publish both fields in one rename. Never expose a half-updated choice.
select_gateway_image() (
  set -e
  local env_file="$1" image="$2" version="$3" next_env
  next_env="$(mktemp "${env_file}.selection.XXXXXXXX")"
  trap 'rm -f "$next_env"' EXIT
  cat "$env_file" >"$next_env"
  set_env_var "$next_env" NIU_IMAGE "$image"
  set_env_var "$next_env" NIU_VERSION "$version"
  mv "$next_env" "$env_file"
)

start_gateway_image() (
  local dir="$1" env_file="$2" image="$3" port="$4"
  cd "$dir" || return 1
  export NIU_IMAGE="$image"
  verify_compose_image "$env_file" "$image" &&
    docker compose --env-file "$env_file" up -d niu &&
    wait_for_ready "$port" 60 &&
    verify_running_image "$env_file" "$image"
)

check_rollback_schema() {
  local dir="$1"
  local env_file="$2"
  local image="$3"
  (
    cd "$dir" || exit 1
    docker compose --env-file "$env_file" up -d postgres || exit 1
    local elapsed=0
    until docker compose --env-file "$env_file" exec -T postgres pg_isready -U niu -d niu >/dev/null 2>&1; do
      if (( elapsed >= 30 )); then
        echo "error: PostgreSQL did not become ready for schema verification." >&2
        exit 1
      fi
      sleep 1
      elapsed=$(( elapsed + 1 ))
    done
    verify_rollback_image "$env_file" "$image"
  )
}

cmd_upgrade() {
  local dir="$1"
  local target_tag="$2"
  local require_rollback="$3"
  local standby_tag="${4:-}"

  require_cmd docker
  require_docker_compose
  require_cmd curl
  require_cmd gzip
  local env_file="${dir}/.env"
  if [[ ! -f "$env_file" || ! -f "${dir}/compose.yaml" ]]; then
    echo "error: no existing Niu installation found in ${dir} (missing .env or compose.yaml)." >&2
    exit 1
  fi

  dir="$(cd "$dir" && pwd)"
  env_file="${dir}/.env"

  local current_image
  current_image="$(get_env_var "$env_file" NIU_IMAGE)"
  local current_version
  current_version="$(get_env_var "$env_file" NIU_VERSION)"
  local port
  port="$(get_env_var "$env_file" NIU_HOST_PORT)"
  port="${port:-$DEFAULT_PORT}"
  local target_image
  target_image="$(release_image "$target_tag")"

  local rollback_image="$current_image" rollback_version="$current_version"
  if [[ -n "$standby_tag" ]]; then
    require_rollback=1
    rollback_version="$standby_tag"
    rollback_image="$(release_image "$standby_tag")"
    if [[ "$rollback_image" != *@sha256:* ]]; then
      echo "error: an explicit standby must have a published image digest." >&2
      exit 1
    fi
  fi
  if [[ "$require_rollback" == 1 && ( -z "$rollback_image" || "$rollback_image" == "$target_image" ) ]]; then
    echo "error: a distinct rollback image is required before cutover." >&2
    exit 1
  fi

  verify_compose_image "$env_file" "$target_image"
  if [[ "$require_rollback" == 1 ]]; then
    verify_compose_image "$env_file" "$rollback_image"
  fi
  echo "Upgrading Niu in ${dir}: ${current_version:-unknown} -> ${target_tag}"
  mkdir -p "${dir}/backups"
  local timestamp
  timestamp="$(date -u +%Y%m%dT%H%M%SZ)"
  local backup_file="${dir}/backups/niu-pre-upgrade-${timestamp}-$$.sql.gz"

  echo "1/4 Backing up PostgreSQL database to ${backup_file} ..."
  (
    cd "$dir"
    umask 077
    set -o noclobber
    docker compose --env-file "$env_file" exec -T postgres pg_dump -U niu -d niu | gzip >"$backup_file"
  )
  if [[ ! -s "$backup_file" ]]; then
    echo "error: PostgreSQL backup is empty; refusing to upgrade." >&2
    exit 1
  fi

  echo "2/4 Preparing target image ${target_image} ..."
  prepare_image "$dir" "$target_tag" "$target_image"
  if [[ -n "$standby_tag" ]]; then
    echo "Preparing rollback release ${standby_tag} (${rollback_image}) ..."
    prepare_image "$dir" "$standby_tag" "$rollback_image"
  fi

  echo "3/4 Verifying encryption and rollback on a restored copy ..."
  (
    cd "$dir"
    local inspection_db="niu_upgrade_check_${timestamp}_$$"
    local password
    password="$(get_env_var "$env_file" POSTGRES_PASSWORD)"
    docker compose --env-file "$env_file" exec -T postgres createdb -U niu "$inspection_db"
    trap 'docker compose --env-file "$env_file" exec -T postgres dropdb -U niu "$inspection_db"' EXIT
    gzip -dc "$backup_file" | docker compose --env-file "$env_file" exec -T postgres \
      psql -X -v ON_ERROR_STOP=1 -U niu -d "$inspection_db" >/dev/null
    export NIU_IMAGE="$target_image"
    export NIU_DATABASE_URL="postgres://niu:${password}@postgres:5432/${inspection_db}"
    docker compose --env-file "$env_file" run --rm --no-deps -e NIU_DATABASE_URL niu --migrate-only
    docker compose --env-file "$env_file" run --rm --no-deps -e NIU_DATABASE_URL niu --check-encryption
    if [[ -n "$rollback_image" ]] && verify_rollback_image "$env_file" "$rollback_image" -e NIU_DATABASE_URL; then
      echo "The rollback image verified the upgraded copy. Rollback will recheck the live database."
    elif [[ "$require_rollback" == 1 ]]; then
      echo "error: the rollback image could not verify the upgraded copy. Stopped before cutover." >&2
      exit 1
    else
      echo "warning: rollback to the installed image is unverified. Prepare a compatible forward fix." >&2
    fi
  )

  ensure_capture_policy "$dir"
  (
    local next_env
    next_env="$(mktemp "${env_file}.upgrade.XXXXXXXX")"
    trap 'rm -f "$next_env"' EXIT
    cp "$env_file" "$next_env"
    set_env_var "$next_env" NIU_PREVIOUS_IMAGE "$current_image"
    set_env_var "$next_env" NIU_PREVIOUS_VERSION "$current_version"
    set_env_var "$next_env" NIU_PREVIOUS_BACKUP "$backup_file"
    set_env_var "$next_env" NIU_ROLLBACK_IMAGE "$rollback_image"
    set_env_var "$next_env" NIU_ROLLBACK_VERSION "$rollback_version"
    set_env_var "$next_env" NIU_VERSION "$target_tag"
    set_env_var "$next_env" NIU_IMAGE "$target_image"
    mv "$next_env" "$env_file"
  )

  echo "4/4 Applying container update and verifying readiness ..."
  if start_gateway_image "$dir" "$env_file" "$target_image" "$port"; then
    echo "Upgrade to Niu ${target_tag} completed successfully."
    return 0
  fi

  echo "error: Niu ${target_tag} could not start or become ready." >&2
  # If startup failed before migrating, the original version may be the
  # compatible choice. Neither path restores an old dump over new writes.
  if [[ -z "$rollback_image" ]] || ! check_rollback_schema "$dir" "$env_file" "$rollback_image"; then
    if [[ -n "$current_image" && "$rollback_image" != "$current_image" ]] &&
      check_rollback_schema "$dir" "$env_file" "$current_image"; then
      rollback_image="$current_image"
      rollback_version="$current_version"
    else
      echo "error: no rollback image verified the current database. Keep the backup and select a compatible release with rollback --version." >&2
      exit 1
    fi
  fi
  echo "Rolling back the container to ${rollback_image} ..." >&2
  select_gateway_image "$env_file" "$rollback_image" "$rollback_version"
  if start_gateway_image "$dir" "$env_file" "$rollback_image" "$port"; then
    echo "Image rollback completed with the database unchanged." >&2
    exit 1
  fi
  select_gateway_image "$env_file" "$target_image" "$target_tag"
  (cd "$dir" && NIU_IMAGE="$target_image" docker compose --env-file "$env_file" up -d niu) || true
  echo "error: the rollback image also failed to become ready. Restored the upgrade image selection and preserved the database." >&2
  exit 1
}

cmd_rollback() {
  local dir="$1"
  local requested_tag="${2:-}"

  require_cmd docker
  require_docker_compose
  require_cmd curl

  if [[ ! -d "$dir" || ! -f "${dir}/.env" || ! -f "${dir}/compose.yaml" ]]; then
    echo "error: no existing Niu installation found in ${dir} (missing .env or compose.yaml)." >&2
    exit 1
  fi
  dir="$(cd "$dir" && pwd)"
  local env_file="${dir}/.env"
  local port current_image current_version rollback_image rollback_tag
  port="$(get_env_var "$env_file" NIU_HOST_PORT)"
  port="${port:-$DEFAULT_PORT}"
  current_image="$(get_env_var "$env_file" NIU_IMAGE)"
  current_version="$(get_env_var "$env_file" NIU_VERSION)"

  if [[ -n "$requested_tag" ]]; then
    rollback_tag="$requested_tag"
    rollback_image="$(release_image "$rollback_tag")"
    prepare_image "$dir" "$rollback_tag" "$rollback_image"
  else
    rollback_image="$(get_env_var "$env_file" NIU_ROLLBACK_IMAGE)"
    rollback_tag="$(get_env_var "$env_file" NIU_ROLLBACK_VERSION)"
    if [[ -z "$rollback_image" ]]; then
      rollback_image="$(get_env_var "$env_file" NIU_PREVIOUS_IMAGE)"
      rollback_tag="$(get_env_var "$env_file" NIU_PREVIOUS_VERSION)"
    fi
    if [[ -z "$rollback_image" ]]; then
      echo "error: NIU_PREVIOUS_IMAGE is not recorded. Choose a compatible image with rollback --version." >&2
      exit 1
    fi
    if [[ -z "$rollback_tag" && "$rollback_image" != *@* ]]; then
      rollback_tag="${rollback_image##*:}"
    fi
  fi

  if ! check_rollback_schema "$dir" "$env_file" "$rollback_image"; then
    echo "error: rollback image could not verify the current schema and encryption key. The configured image and database were left in place." >&2
    exit 1
  fi

  ensure_capture_policy "$dir"
  echo "Rolling back Niu to ${rollback_image} ..."
  select_gateway_image "$env_file" "$rollback_image" "$rollback_tag"
  if start_gateway_image "$dir" "$env_file" "$rollback_image" "$port"; then
    echo "Rollback to ${rollback_image} completed with the database unchanged."
    return 0
  fi

  select_gateway_image "$env_file" "$current_image" "$current_version"
  if start_gateway_image "$dir" "$env_file" "$current_image" "$port"; then
    echo "error: rollback failed readiness. Restored the original image with the database unchanged." >&2
  else
    echo "error: neither image became ready. Restored the original image selection and preserved the database." >&2
  fi
  exit 1
}

cmd_status() {
  local dir="$1"
  require_cmd curl
  if [[ -d "$dir" ]]; then
    dir="$(cd "$dir" && pwd)"
  fi
  local env_file="${dir}/.env"
  local version="unknown"
  local image="unknown"
  local port="$DEFAULT_PORT"
  if [[ -f "$env_file" ]]; then
    version="$(get_env_var "$env_file" NIU_VERSION)"
    image="$(get_env_var "$env_file" NIU_IMAGE)"
    local p
    p="$(get_env_var "$env_file" NIU_HOST_PORT)"
    [[ -n "$p" ]] && port="$p"
  fi
  echo "Directory: ${dir}"
  echo "Version:   ${version:-unknown}"
  echo "Image:     ${image:-unknown}"
  if [[ -f "${dir}/compose.yaml" ]]; then
    require_cmd docker
    require_docker_compose
    (cd "$dir" && docker compose ps)
    if [[ -n "$image" && "$image" != unknown ]]; then
      verify_compose_image "$env_file" "$image"
      verify_running_image "$env_file" "$image"
    fi
  fi
  echo -n "Readiness: "
  curl --silent --max-time 3 "http://127.0.0.1:${port}/readyz" || echo "unreachable"
  echo ""
}

require_option_value() {
  local opt="$1"
  local remaining="$2"
  if (( remaining < 2 )); then
    echo "error: option '${opt}' requires a value." >&2
    usage >&2
    exit 1
  fi
}

main() {
  if [[ $# -eq 0 ]]; then
    usage
    exit 1
  fi

  local subcommand="$1"
  shift

  local version="$DEFAULT_VERSION"
  local requested_dir=""
  local port="$DEFAULT_PORT"
  local rollback_tag=""
  local require_rollback=0
  local standby_tag=""

  while [[ $# -gt 0 ]]; do
    case "$1" in
      --version)
        require_option_value "$1" "$#"
        if [[ -z "$2" ]]; then
          echo "error: option '$1' requires a value." >&2
          usage >&2
          exit 1
        fi
        version="$(normalize_tag "$2")"
        rollback_tag="$version"
        shift 2
        ;;
      --dir)
        require_option_value "$1" "$#"
        if [[ -z "$2" ]]; then
          echo "error: option '$1' requires a non-empty path." >&2
          usage >&2
          exit 1
        fi
        requested_dir="$2"
        shift 2
        ;;
      --port)
        require_option_value "$1" "$#"
        if [[ ! "$2" =~ ^[0-9]+$ ]] || (( 10#$2 < 1 || 10#$2 > 65535 )); then
          echo "error: --port must be an integer between 1 and 65535 (got '$2')." >&2
          exit 1
        fi
        port="$2"
        shift 2
        ;;
      --rollback-version)
        if [[ "$subcommand" != upgrade || -n "$standby_tag" ]]; then
          echo "error: --rollback-version is valid once, only for upgrade." >&2
          exit 1
        fi
        require_option_value "$1" "$#"
        standby_tag="$(normalize_tag "$2")"
        require_rollback=1
        shift 2
        ;;
      --require-rollback)
        if [[ "$subcommand" != upgrade ]]; then
          echo "error: --require-rollback is valid only for upgrade." >&2
          exit 1
        fi
        require_rollback=1
        shift
        ;;
      --keep-data)
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        echo "error: unknown option '$1'" >&2
        usage
        exit 1
        ;;
    esac
  done

  version="$(normalize_tag "$version")"
  local dir
  dir="$(resolve_install_dir "$requested_dir")"

  case "$subcommand" in
    install)
      cmd_install "$dir" "$version" "$port"
      ;;
    upgrade)
      cmd_upgrade "$dir" "$version" "$require_rollback" "$standby_tag"
      ;;
    rollback)
      cmd_rollback "$dir" "$rollback_tag"
      ;;
    status)
      cmd_status "$dir"
      ;;
    -h|--help|help)
      usage
      ;;
    *)
      echo "error: unknown command '${subcommand}'" >&2
      usage
      exit 1
      ;;
  esac
}

if [[ "${NIU_INSTALL_SH_SOURCE_ONLY:-0}" != "1" ]]; then
  main "$@"
fi
