#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v040-production.XXXXXX")"
server_pid=""
cleanup() {
    [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null || true
    [[ -n "$server_pid" ]] && wait "$server_pid" 2>/dev/null || true
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

cargo build --offline -p cargo-solarix
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$work_root/app"

cd "$work_root/app"

# Generate the real client/SSR sources before checking the production graph.
(
    cargo run --offline -- --port 39126
) >"$work_root/server.log" 2>&1 &
server_pid=$!
# Wait for the dev server to start and serve the manifest.
# CI runners can be slower, so allow up to 180s (120 * 0.25 + 60 * 0.5 = 60s was too tight).
for attempt in $(seq 1 240); do
    if curl --silent --fail "http://127.0.0.1:39126/__solarix/manifest.json" >/dev/null; then
        break
    fi
    sleep 0.25
done
# Wait for the build to complete and generated files to be written.
# The dev server logs "solarix build" when a generation is published.
for attempt in $(seq 1 120); do
    if test -f src/generated/client/mod.rs && test -f src/generated/ssr/mod.rs; then
        break
    fi
    sleep 0.5
done
# Source maps must be generated for both client and SSR targets.
# The compiler emits SourceMapEntry for each generated span mapping back to .rs source.
# In development, these are stored in the generation's diagnostics.json.
# Wait for a successful build generation (manifest returns generation > 0).
# CI runners can be slower, allow up to 150s (300 * 0.5s).
active_gen_dir=0
for attempt in $(seq 1 300); do
    manifest="$(curl --silent "http://127.0.0.1:39126/__solarix/manifest.json" 2>/dev/null || echo '{}')"
    # Check if manifest is valid JSON and has generation > 0
    if echo "$manifest" | jq -e '.generation' >/dev/null 2>&1; then
        gen="$(echo "$manifest" | jq -r '.generation // 0')"
        if [[ "$gen" != "null" ]] && [[ "$gen" -gt 0 ]] 2>/dev/null; then
            active_gen_dir="$gen"
            break
        fi
    fi
    sleep 0.5
done
if [[ "$active_gen_dir" -eq 0 ]]; then
    echo "no successful build generation after timeout" >&2
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    exit 1
fi
diagnostics_file="target/solarix/dev/generations/$active_gen_dir/diagnostics.json"
test -f "$diagnostics_file"

# Verify source maps contain valid entries for both targets
# Structure: source_maps[0].targets.{client,ssr}
client_map_entries="$(jq '.source_maps[0].targets.client | length' "$diagnostics_file")"
ssr_map_entries="$(jq '.source_maps[0].targets.ssr | length' "$diagnostics_file")"
if [[ "$client_map_entries" -eq 0 ]] || [[ "$ssr_map_entries" -eq 0 ]]; then
    echo "source map is empty (client: $client_map_entries, ssr: $ssr_map_entries)" >&2
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    exit 1
fi

kill "$server_pid" 2>/dev/null || true
wait "$server_pid" 2>/dev/null || true
server_pid=""

# The generated application keeps the host-only CLI in a native target section.
# The production/client dependency graph must not resolve it for WASM.
tree="$(cargo tree --offline --target wasm32-unknown-unknown -e normal)"
if grep -q 'cargo-solarix' <<<"$tree"; then
    echo "cargo-solarix leaked into the WASM production dependency graph" >&2
    exit 1
fi

cargo build --offline --release --lib --target wasm32-unknown-unknown
wasm="$work_root/app/target/wasm32-unknown-unknown/release/app.wasm"
test -s "$wasm"

# Development-only protocol and overlay identifiers must not be present in the
# production WASM artifact. The production HTML is not served by cargo-solarix.
if strings "$wasm" | grep -E -q 'solarix-dev|__solarix/(ws|manifest|diagnostics)|SOLARIX_CLIENT_GENERATION'; then
    echo "development-only identifier leaked into the production WASM artifact" >&2
    exit 1
fi

echo "solarix v0.4.0 production-exclusion gate passed"
