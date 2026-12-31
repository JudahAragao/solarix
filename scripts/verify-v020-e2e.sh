#!/usr/bin/env bash
set -euo pipefail

# Reproducible host-side acceptance gate for the v0.2.0 consumer workflow.
# It intentionally uses only the CLI, Cargo, curl and Python's standard
# library so it does not introduce another workspace package.

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-e2e.XXXXXX")"
app_root="$work_root/app"
port="${SOLARIX_E2E_PORT:-39123}"
client_only_port=$((port + 1))
failure_port=$((port + 2))
server_pid=""

stop_server() {
    if [[ -n "$server_pid" ]]; then
        kill "$server_pid" 2>/dev/null || true
        wait "$server_pid" 2>/dev/null || true
        server_pid=""
    fi
}

cleanup() {
    stop_server
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

wait_manifest() {
    local wait_port="$1"
    python3 - "$wait_port" <<'PY'
import json, socket, sys, time
port = int(sys.argv[1])
# CI runners can be slower; allow up to 180s for initial manifest
deadline = time.time() + 180
while time.time() < deadline:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1) as sock:
            sock.sendall(b"GET /__solarix/manifest.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            data = sock.recv(1024 * 1024)
            body = data.split(b"\r\n\r\n", 1)[1]
            manifest = json.loads(body)
            assert manifest["protocol"] == "solarix-dev/v1"
            assert manifest["assets"]["js"]["sha256"]
            assert manifest["assets"]["wasm"]["sha256"]
            assert manifest["compiler_version"] == "0.2.0"
            break
    except (OSError, ValueError, AssertionError, IndexError):
        time.sleep(0.25)
else:
    raise SystemExit(f"Solarix server on port {port} did not become ready")
PY
}

cargo build --offline -p solarix-cli
rustc --version
cargo --version
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"
python3 - "$app_root/public/fixture.css" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
path.write_text("body { color: black; }\n")
PY

(
    cd "$app_root"
    cargo run --offline -- --port "$port"
) >"$work_root/server.log" 2>&1 &
server_pid=$!

wait_manifest "$port"

curl --fail --silent "http://127.0.0.1:$port/" >"$work_root/page.html"
grep -q 'solarix-app' "$work_root/page.html"
grep -q '__solarix-state' "$work_root/page.html"
curl --fail --silent "http://127.0.0.1:$port/fixture.css" >/dev/null
if [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' "http://127.0.0.1:$port/../Cargo.toml")" != "404" ]]; then
    echo "source traversal was served" >&2
    exit 1
fi
if [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' "http://127.0.0.1:$port/Cargo.toml")" != "404" ]]; then
    echo "Cargo.toml was served" >&2
    exit 1
fi
js_content_type="$(curl --silent --output /dev/null --write-out '%{content_type}' "http://127.0.0.1:$port/__solarix/assets/1/app.js")"
if [[ "$js_content_type" != application/javascript* ]]; then
    echo "unexpected JavaScript content type: $js_content_type" >&2
    exit 1
fi

python3 - "$port" "$app_root/src/app.rsx" "$app_root/src/client.rs" "$app_root/valid.rsx" <<'PY'
import base64, json, pathlib, socket, sys, time
port = int(sys.argv[1])
app_source = pathlib.Path(sys.argv[2])
client_source = pathlib.Path(sys.argv[3])
valid_copy = pathlib.Path(sys.argv[4])

def recv_frame(sock, pending):
    while len(pending) < 2:
        pending += sock.recv(4096)
    first, second = pending[:2]
    pending = pending[2:]
    length = second & 0x7f
    if length == 126:
        while len(pending) < 2:
            pending += sock.recv(4096)
        length = int.from_bytes(pending[:2], "big")
        pending = pending[2:]
    elif length == 127:
        while len(pending) < 8:
            pending += sock.recv(4096)
        length = int.from_bytes(pending[:8], "big")
        pending = pending[8:]
    while len(pending) < length:
        pending += sock.recv(4096)
    return pending[:length].decode(), pending[length:]

def read_message(sock, pending, wanted=None, minimum=None, deadline=90):
    end = time.time() + deadline
    while time.time() < end:
        frame, pending = recv_frame(sock, pending)
        message = json.loads(frame)
        assert message["protocol"] == "solarix-dev/v1", message
        if wanted is not None and message["type"] == wanted and message["generation"] >= (minimum or 0):
            return message, pending
    raise SystemExit(f"timed out waiting for {wanted} >= {minimum}")

def connect(token):
    key = base64.b64encode(b"solarix-e2e-key").decode()
    sock = socket.create_connection(("127.0.0.1", port), timeout=2)
    sock.settimeout(90)
    request = (
        f"GET /__solarix/ws?token={token} HTTP/1.1\r\n"
        "Host: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    ).encode()
    sock.sendall(request)
    response = b""
    while b"\r\n\r\n" not in response:
        response += sock.recv(4096)
    assert b"101 Switching Protocols" in response
    pending = response.split(b"\r\n\r\n", 1)[1]
    hello, pending = read_message(sock, pending, "hello", 0)
    assert hello["payload"]["hmr"] is True
    assert hello["payload"]["token"] == token
    assert isinstance(hello["payload"]["generation"], int)
    current, pending = read_message(sock, pending, "build_succeeded", hello["generation"])
    assert set(current["payload"]) >= {"client_changed", "ssr_changed", "assets"}
    assert current["payload"]["assets"]["js"].endswith(f"/{current['generation']}/app.js")
    assert current["payload"]["assets"]["wasm"].endswith(f"/{current['generation']}/app_bg.wasm")
    sock.sendall(websocket_text({
        "protocol": "solarix-dev/v1",
        "type": "hello",
        "generation": current["generation"],
        "payload": {"token": token, "generation": current["generation"]},
    }))
    return sock, pending, hello, current

def websocket_text(value):
    payload = json.dumps(value).encode()
    mask = b"\x01\x02\x03\x04"
    masked = bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
    header = bytearray([0x81])
    if len(payload) < 126:
        header.append(0x80 | len(payload))
    elif len(payload) <= 0xFFFF:
        header.append(0x80 | 126)
        header.extend(len(payload).to_bytes(2, "big"))
    else:
        header.append(0x80 | 127)
        header.extend(len(payload).to_bytes(8, "big"))
    return bytes(header) + mask + masked

with socket.create_connection(("127.0.0.1", port), timeout=2) as http:
    http.sendall(b"GET /__solarix/manifest.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
    manifest = json.loads(http.recv(1024 * 1024).split(b"\r\n\r\n", 1)[1])
token = manifest["websocket_token"]

bad = socket.create_connection(("127.0.0.1", port), timeout=2)
bad.sendall(
    (
        "GET /__solarix/ws?token=wrong HTTP/1.1\r\nHost: localhost\r\n"
        "Upgrade: websocket\r\nConnection: Upgrade\r\n"
        "Sec-WebSocket-Key: c29saXJpeC1lMmUta2V5\r\nSec-WebSocket-Version: 13\r\n\r\n"
    ).encode()
)
assert b"401 Unauthorized" in bad.recv(4096)
bad.close()

ws, pending, hello, current = connect(token)
first_generation = current["generation"]
valid_copy.write_text(app_source.read_text())
app_source.write_text(app_source.read_text().replace("Development scaffold", "Generation two"))
started, pending = read_message(ws, pending, "build_started", first_generation + 1)
assert "src/app.rsx" in started["payload"]["changed_paths"], started
succeeded, pending = read_message(ws, pending, "build_succeeded", started["generation"])
assert succeeded["payload"]["client_changed"] is True
assert succeeded["payload"]["ssr_changed"] is True
reload, pending = read_message(ws, pending, "reload", succeeded["generation"])
assert reload["payload"]["reason"] == "ssr_changed"
second_generation = reload["generation"]
ws.close()

# Reconnect receives hello and the current generation before future events.
ws, pending, hello, current = connect(token)
assert current["generation"] == second_generation
client_source.write_text(client_source.read_text().replace('const SOLARIX_CLIENT_GENERATION: &str = "one"', 'const SOLARIX_CLIENT_GENERATION: &str = "two"'))
started, pending = read_message(ws, pending, "build_started", second_generation + 1)
assert "src/client.rs" in started["payload"]["changed_paths"], started
succeeded, pending = read_message(ws, pending, "build_succeeded", started["generation"])
assert succeeded["payload"]["client_changed"] is True
assert succeeded["payload"]["ssr_changed"] is False
hmr, pending = read_message(ws, pending, "hmr", succeeded["generation"])
assert hmr["payload"]["hmr"] is True
assert hmr["payload"]["js"].endswith(f"/{hmr['generation']}/app.js")
assert hmr["payload"]["wasm"].endswith(f"/{hmr['generation']}/app_bg.wasm")
third_generation = hmr["generation"]

# A failed rebuild keeps the active generation and carries structured diagnostics.
app_source.write_text(valid_copy.read_text().replace("</div>", "</broken>"))
failed, pending = read_message(ws, pending, "build_failed", third_generation + 1)
assert failed["payload"]["active_generation"] == third_generation
assert failed["payload"]["diagnostics"], failed
first_diag = failed["payload"]["diagnostics"][0]
assert first_diag["phase"] == "compiler", first_diag
assert first_diag["code"].startswith("E-"), first_diag
assert first_diag["file"] == "src/app.rsx", first_diag
assert isinstance(first_diag["line"], int) and first_diag["line"] >= 1
assert isinstance(first_diag["column"], int) and first_diag["column"] >= 1
assert first_diag["message"]
app_source.write_text(valid_copy.read_text())
succeeded, pending = read_message(ws, pending, "build_succeeded", failed["generation"] + 1)
assert succeeded["generation"] > third_generation
reload, pending = read_message(ws, pending, "reload", succeeded["generation"])
ws.close()
PY

for attempt in $(seq 1 120); do
    if grep -q "build .* failed" "$work_root/server.log"; then
        break
    fi
    sleep 0.25
    if [[ "$attempt" == 120 ]]; then
        echo "failed build was not reported" >&2
        exit 1
    fi
done

# The active application is still available after the failed build.
curl --fail --silent "http://127.0.0.1:$port/" | grep -q 'solarix-app'
stop_server

# Client-only mode: app.ssr = false serves an empty mount root and no SSR child.
python3 - "$app_root/solarix.toml" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
path.write_text(path.read_text().replace("ssr = true", "ssr = false"))
PY
cp "$app_root/src/client.rs" "$work_root/client.two.rs"
python3 - "$app_root/src/client.rs" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
path.write_text(path.read_text().replace('const SOLARIX_CLIENT_GENERATION: &str = "two"', 'const SOLARIX_CLIENT_GENERATION: &str = "one"'))
PY
(
    cd "$app_root"
    cargo run --offline -- --port "$client_only_port"
) >"$work_root/client-only.log" 2>&1 &
server_pid=$!
wait_manifest "$client_only_port"
curl --fail --silent "http://127.0.0.1:$client_only_port/" >"$work_root/client-only.html"
grep -q 'ssr: false' "$work_root/client-only.html"
grep -q '<div id="app"></div>' "$work_root/client-only.html"
curl --fail --silent "http://127.0.0.1:$client_only_port/__solarix/assets/1/app.js" >/dev/null
stop_server

# First-build failure: the process remains alive and serves only the error page.
python3 - "$app_root/solarix.toml" "$app_root/src/app.rsx" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
path.write_text(path.read_text().replace("ssr = false", "ssr = true"))
source = pathlib.Path(sys.argv[2])
source.write_text(source.read_text().replace("</div>", "</broken>"))
PY
(
    cd "$app_root"
    cargo run --offline -- --port "$failure_port"
) >"$work_root/first-failure.log" 2>&1 &
server_pid=$!
python3 - "$failure_port" <<'PY'
import sys, time, urllib.request
port = int(sys.argv[1])
deadline = time.time() + 90
while time.time() < deadline:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=1) as response:
            body = response.read().decode("utf-8", "replace")
        if "solarix-dev-overlay" in body and "error[" in body:
            break
    except Exception:
        pass
    time.sleep(0.25)
else:
    raise SystemExit("first failed build did not serve the development error page")
PY
kill -0 "$server_pid" 2>/dev/null
stop_server

# Multi-file modules + css!: SSR renders the style in <head>; editing the CSS
# triggers a new generation and root HMR without a full reload.
multi_root="$work_root/multi"
multi_port=$((port + 3))
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$multi_root"
python3 - "$multi_root" <<'PY'
import pathlib, sys
root = pathlib.Path(sys.argv[1])
(root / "src/app.rsx").write_text('''css!("app.css");
mod menu;
use menu::{Menu, MenuProps};

#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;

#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;

pub fn App() -> DomNode {
    <main><h1>Multi</h1><Menu /></main>
}
''')
(root / "src/menu.rsx").write_text('''css!("menu.css");

#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;

#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;

pub struct MenuProps {}

pub fn Menu(_props: MenuProps) -> DomNode {
    <nav class="menu">Menu</nav>
}
''')
(root / "src/app.css").write_text("body { margin: 0; }\n")
(root / "src/menu.css").write_text(".menu { color: red; }\n")
PY
(
    cd "$multi_root"
    cargo run --offline -- --port "$multi_port"
) >"$work_root/multi.log" 2>&1 &
server_pid=$!
wait_manifest "$multi_port"
curl --fail --silent "http://127.0.0.1:$multi_port/" >"$work_root/multi.html"
grep -q '<style data-solarix-css="src/menu.css">.menu { color: red; }' "$work_root/multi.html"
grep -q '<style data-solarix-css="src/app.css">body { margin: 0; }' "$work_root/multi.html"
grep -q '<nav class="menu">Menu</nav>' "$work_root/multi.html"

python3 - "$multi_port" "$multi_root/src/menu.css" <<'PY'
import base64, json, pathlib, socket, sys, time
port = int(sys.argv[1])
css_path = pathlib.Path(sys.argv[2])

def recv_frame(sock, pending):
    while len(pending) < 2:
        pending += sock.recv(4096)
    first, second = pending[:2]
    pending = pending[2:]
    length = second & 0x7f
    if length == 126:
        while len(pending) < 2:
            pending += sock.recv(4096)
        length = int.from_bytes(pending[:2], "big")
        pending = pending[2:]
    while len(pending) < length:
        pending += sock.recv(4096)
    return pending[:length].decode(), pending[length:]

def read_message(sock, pending, wanted=None, minimum=None, deadline=90):
    end = time.time() + deadline
    while time.time() < end:
        frame, pending = recv_frame(sock, pending)
        message = json.loads(frame)
        assert message["protocol"] == "solarix-dev/v1", message
        if wanted is not None and message["type"] == wanted and message["generation"] >= (minimum or 0):
            return message, pending
    raise SystemExit(f"timed out waiting for {wanted} >= {minimum}")

with socket.create_connection(("127.0.0.1", port), timeout=2) as http:
    http.sendall(b"GET /__solarix/manifest.json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
    manifest = json.loads(http.recv(1024 * 1024).split(b"\r\n\r\n", 1)[1])
token = manifest["websocket_token"]
key = base64.b64encode(b"solarix-css-key").decode()
sock = socket.create_connection(("127.0.0.1", port), timeout=2)
sock.settimeout(90)
sock.sendall((
    f"GET /__solarix/ws?token={token} HTTP/1.1\r\nHost: localhost\r\n"
    "Upgrade: websocket\r\nConnection: Upgrade\r\n"
    f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
).encode())
response = b""
while b"\r\n\r\n" not in response:
    response += sock.recv(4096)
assert b"101 Switching Protocols" in response
pending = response.split(b"\r\n\r\n", 1)[1]
hello, pending = read_message(sock, pending, "hello", 0)
current, pending = read_message(sock, pending, "build_succeeded", hello["generation"])
first_generation = current["generation"]
css_path.write_text(".menu { color: blue; }\n")
started, pending = read_message(sock, pending, "build_started", first_generation + 1)
assert "src/menu.css" in started["payload"]["changed_paths"], started
succeeded, pending = read_message(sock, pending, "build_succeeded", started["generation"])
assert succeeded["payload"]["client_changed"] is True, succeeded
assert succeeded["payload"]["ssr_changed"] is False, succeeded
hmr, pending = read_message(sock, pending, "hmr", succeeded["generation"])
assert hmr["payload"]["hmr"] is True, hmr
assert hmr["generation"] > first_generation
sock.close()
PY

curl --fail --silent "http://127.0.0.1:$multi_port/" >"$work_root/multi-updated.html"
grep -q '<style data-solarix-css="src/menu.css">.menu { color: blue; }' "$work_root/multi-updated.html"
stop_server

# Production build of the multi-file app keeps the style tag in index.html.
(
    cd "$multi_root"
    cargo run --offline -- build >"$work_root/multi-build.log" 2>&1
)
grep -q '<style data-solarix-css="src/menu.css">.menu { color: blue; }' "$multi_root/target/solarix/build/index.html"
grep -q '<style data-solarix-css="src/app.css">body { margin: 0; }' "$multi_root/target/solarix/build/index.html"

echo "solarix v0.2.0 E2E gate passed"