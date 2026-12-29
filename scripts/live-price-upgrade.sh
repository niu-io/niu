#!/usr/bin/env bash
# Run only against local candidate images in an isolated Compose deployment.
set -euo pipefail
: "${NIU_PREVIOUS_IMAGE:?Set NIU_PREVIOUS_IMAGE}"
: "${NIU_IMAGE:?Set NIU_IMAGE}"
cd "$(dirname "$0")/.."
candidate=$NIU_IMAGE
export COMPOSE_PROJECT_NAME="niu-price-$(openssl rand -hex 8)"
export NIU_HOST_PORT=5688
export POSTGRES_PASSWORD=$(openssl rand -hex 32)
export NIU_ADMIN_TOKENS="niu_admin_$(openssl rand -hex 32)"
export NIU_VENDOR_ENCRYPTION_KEY=$(openssl rand -hex 32)
export OPENROUTER_API_KEY='' NIU_AUTH_PUBLIC_ORIGIN=''
export CHECK_DIR
CHECK_DIR=$(mktemp -d)
compose() { docker compose --env-file /dev/null -f compose.yaml "$@"; }
cleanup() {
  compose down -v
  rm -f "$CHECK_DIR"/{before.dump,after.dump,provider.json,source.json}
  rmdir "$CHECK_DIR"
}
trap cleanup EXIT
db() { compose exec -T postgres "$@"; }
start() {
  NIU_IMAGE=$1 compose up -d --wait --wait-timeout 150 --no-build --pull never niu
  curl -fsS --retry 10 --retry-delay 1 --retry-all-errors --max-time 3 http://127.0.0.1:5688/readyz
  local has_prices
  local -a args=("$2")
  if [[ $2 == baseline ]]; then
    # Packages predating saved price sources can only exercise creation after upgrade.
    has_prices=$(db psql -XAtq -v ON_ERROR_STOP=1 -U niu -d niu -c "SELECT to_regclass('public.provider_price_sources') IS NOT NULL")
    case "$has_prices" in
      t) args+=(--existing-prices) ;;
      f) echo "Previous package predates saved price sources" ;;
      *) echo "Unable to verify previous pricing schema" >&2; return 1 ;;
    esac
  fi
  python3 scripts/live-price-upgrade.py "${args[@]}"
  compose stop niu
}
backup() { db pg_dump -U niu -Fc niu > "$CHECK_DIR/$1.dump"; }
restore() {
  db dropdb -U niu niu
  db createdb -U niu niu
  db pg_restore -U niu -e -d niu < "$CHECK_DIR/$1.dump"
}
compose up -d --wait postgres
start "$NIU_PREVIOUS_IMAGE" baseline
backup before
restore before
start "$candidate" upgraded
backup after
restore before
start "$NIU_PREVIOUS_IMAGE" rollback
restore after
start "$candidate" recovered
