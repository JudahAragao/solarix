#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-release.XXXXXX")"
consumer_pid=""
cleanup() {
    if [[ -n "$consumer_pid" ]]; then
        kill "$consumer_pid" 2>/dev/null || true
        wait "$consumer_pid" 2>/dev/null || true
    fi
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

version="0.2.0"
registry="${SOLARIX_RELEASE_REGISTRY:-}"

# Local package validation catches missing files, path-only dependencies and
# lockfile drift for packages that have no unpublished workspace dependency.
for package in solarix-reactivity solarix-ssr solarix-compiler; do
    cargo package --offline --locked -p "$package" --allow-dirty --no-verify
done

cargo install --offline --locked --path "$repo_root/crates/solarix-cli" --root "$work_root/install"
installed_version="$("$work_root/install/bin/solarix" --version)"
if [[ "$installed_version" != "solarix-cli $version" ]]; then
    echo "unexpected installed version: $installed_version" >&2
    exit 1
fi
"$work_root/install/bin/solarix" new "$work_root/app"
test -f "$work_root/app/Cargo.toml"
test -f "$work_root/app/solarix.toml"
test -f "$work_root/app/src/app.rsx"
test -f "$work_root/app/src/server.rs"

mkdir "$work_root/init-app"
(
    cd "$work_root/init-app"
    "$work_root/install/bin/solarix" init
    "$work_root/install/bin/solarix" init
)
test -f "$work_root/init-app/public/index.html"
test -f "$work_root/init-app/src/app.rsx"

if [[ -n "$registry" ]]; then
    # Publish all six packages in dependency order to the isolated registry.
    for package in solarix-reactivity solarix-ssr solarix-compiler solarix-dom solarix solarix-cli; do
        cargo publish --registry "$registry" --locked --allow-dirty --package "$package"
    done

    # Install from the isolated registry, not from the repository path.
    cargo install --locked --registry "$registry" solarix-cli --version "$version" --root "$work_root/registry-install"
    "$work_root/registry-install/bin/solarix" new "$work_root/consumer"
    test -f "$work_root/consumer/Cargo.toml"
    if grep -q 'path = ' "$work_root/consumer/Cargo.toml"; then
        echo "registry consumer still contains workspace path dependencies" >&2
        exit 1
    fi

    consumer_port="${SOLARIX_RELEASE_PORT:-39127}"
    (
        cd "$work_root/consumer"
        env -u SOLARIX_WORKSPACE_ROOT cargo run -- --port "$consumer_port"
    ) >"$work_root/consumer.log" 2>&1 &
    consumer_pid=$!
    python3 - "$consumer_port" <<'PY'
import json, socket, sys, time
port = int(sys.argv[1])
deadline = time.time() + 180
while time.time() < deadline:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1) as sock:
            sock.sendall(b"GET /__solarix/manifest.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            body = sock.recv(1024 * 1024).split(b"\r\n\r\n", 1)[1]
            manifest = json.loads(body)
            assert manifest["protocol"] == "solarix-dev/v1"
            assert manifest["compiler_version"] == "0.2.0"
            break
    except (OSError, ValueError, AssertionError, IndexError):
        time.sleep(0.5)
else:
    raise SystemExit("registry-installed consumer did not start")
PY
    curl --fail --silent "http://127.0.0.1:$consumer_port/" | grep -q 'solarix-app'
    kill "$consumer_pid" 2>/dev/null || true
    wait "$consumer_pid" 2>/dev/null || true
    consumer_pid=""
else
    echo "SOLARIX_RELEASE_REGISTRY is unset; the isolated registry publish/install/consumer phase is deferred to release CI" >&2
fi

echo "solarix v0.2.0 package/install gate passed"