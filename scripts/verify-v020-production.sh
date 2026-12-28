#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-production.XXXXXX")"
server_pid=""
cleanup() {
    [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null || true
    [[ -n "$server_pid" ]] && wait "$server_pid" 2>/dev/null || true
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

cargo build --offline -p solarix-cli
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$work_root/app"

cd "$work_root/app"

# Generate the real client/SSR sources before checking the production graph.
(
    cargo run --offline -- --port 39126
) >"$work_root/server.log" 2>&1 &
server_pid=$!
for attempt in $(seq 1 120); do
    if curl --silent --fail "http://127.0.0.1:39126/__solarix/manifest.json" >/dev/null; then
        break
    fi
    sleep 0.25
done
test -f src/generated/app_client.rs
test -f src/generated/app_ssr.rs
kill "$server_pid" 2>/dev/null || true
wait "$server_pid" 2>/dev/null || true
server_pid=""

# The generated application keeps the host-only CLI in a native target section.
# The production/client dependency graph must not resolve it for WASM.
tree="$(cargo tree --offline --target wasm32-unknown-unknown -e normal)"
if grep -q 'solarix-cli' <<<"$tree"; then
    echo "solarix-cli leaked into the WASM production dependency graph" >&2
    exit 1
fi

cargo build --offline --release --lib --target wasm32-unknown-unknown
wasm="$work_root/app/target/wasm32-unknown-unknown/release/app.wasm"
test -s "$wasm"

# Development-only protocol and overlay identifiers must not be present in the
# production WASM artifact. The production HTML is not served by solarix-cli.
if strings "$wasm" | grep -E -q 'solarix-dev|__solarix/(ws|manifest|diagnostics)|SOLARIX_CLIENT_GENERATION'; then
    echo "development-only identifier leaked into the production WASM artifact" >&2
    exit 1
fi

echo "solarix v0.2.0 production-exclusion gate passed"
