#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v030-browser.XXXXXX")"
app_root="$work_root/app"
server_port="${SOLARIX_BROWSER_PORT:-39124}"
driver_port="${SOLARIX_WEBDRIVER_PORT:-9515}"
server_pid=""
driver_pid=""

cleanup() {
    [[ -n "$driver_pid" ]] && kill "$driver_pid" 2>/dev/null || true
    [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null || true
    wait "$driver_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    [[ "${KEEP_SOLARIX_E2E:-0}" == "1" ]] || rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

driver="${CHROMEDRIVER:-$(command -v chromedriver || true)}"
if [[ -z "$driver" ]]; then
    echo "chromedriver is required for the browser E2E gate" >&2
    exit 1
fi

cargo build --offline -p cargo-solarix
rustc --version
cargo --version
"$driver" --version
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"
python3 - "$app_root/src/app.rs" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
path.write_text(r'''#[cfg(target_arch = "wasm32")]
type AppRoot = solarix::DomNode;
#[cfg(not(target_arch = "wasm32"))]
type AppRoot = String;

use solarix::prelude::*;
use solarix::rsx;

struct ChildProps {
    context: Context<&'static str>,
}

fn Child(props: ChildProps) -> AppRoot {
    let value = useContext(&props.context);
    rsx! { <span id="provider-value">{value}</span> }
}

pub fn App() -> AppRoot {
    let (count, set_count) = create_signal(0);
    let theme = createContext("dark");
    let count_text = count.clone();
    let count_range = count.clone();
    rsx! { <div><button onClick={move |_| set_count.update(|value| *value += 1)}>Click</button><p>{count_text.get()}</p>{if count_range.get() > 0 { <span>active</span> } else { <span>idle</span> }}<theme.Provider value={"light"}><Child context={theme.clone()} /></theme.Provider></div> }
}
''')
PY

(
    cd "$app_root"
    export SOLARIX_WORKSPACE_ROOT="$repo_root"
    cargo run --offline -- --port "$server_port"
) >"$work_root/server.log" 2>&1 &
server_pid=$!

"$driver" --port="$driver_port" >"$work_root/driver.log" 2>&1 &
driver_pid=$!

if ! python3 - "$app_root/src/app.rs" "$app_root/src/client.rs" "$server_port" "$driver_port" <<'PY'
import json, pathlib, sys, time, urllib.request

app_source = pathlib.Path(sys.argv[1])
client_source = pathlib.Path(sys.argv[2])
server_port = int(sys.argv[3])
driver_port = int(sys.argv[4])
base = f"http://127.0.0.1:{driver_port}"

def request(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method,
        headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=15) as response:
        return json.loads(response.read())

deadline = time.time() + 90
while time.time() < deadline:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{server_port}/", timeout=1):
            break
    except Exception:
        time.sleep(.25)
else:
    raise SystemExit("development server did not become ready")

session = request("POST", "/session", {"capabilities": {"alwaysMatch": {
    "browserName": "chrome",
    "goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox", "--disable-gpu", "--window-size=1280,900"]}
}}})
session_id = session["value"].get("sessionId") or session.get("sessionId")
if not session_id:
    raise SystemExit(f"could not create WebDriver session: {session}")
print("browser", session["value"].get("browserVersion") or session.get("value", {}).get("version", "unknown"))
try:
    request("POST", f"/session/{session_id}/url", {"url": f"http://127.0.0.1:{server_port}/"})
    def script(expression):
        return request("POST", f"/session/{session_id}/execute/sync", {"script": expression, "args": []})["value"]

    def wait_until(expression, timeout=90, description="condition"):
        deadline = time.time() + timeout
        last_error = None
        while time.time() < deadline:
            try:
                if script(expression):
                    return
            except Exception as error:
                last_error = error
            time.sleep(.2)
        print("browser body:", script("return document.body.innerText"), file=sys.stderr)
        print("last event:", script("return window.__solarix_last_dev_event || null"), file=sys.stderr)
        try:
            print("browser logs:", request("POST", f"/session/{session_id}/log", {"type": "browser"}), file=sys.stderr)
        except Exception as error:
            print("browser log read failed:", error, file=sys.stderr)
        raise SystemExit(f"timed out waiting for {description}: {last_error}")

    wait_until(
        "return document.querySelector('#app')?.dataset.solarixClientGeneration === 'one'",
        description="initial root mount",
    )
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '1' && document.body.innerText.includes('active')",
        timeout=10,
        description="initial listener/range interaction",
    )
    wait_until(
        "return document.querySelector('#provider-value')?.textContent === 'light'",
        timeout=10,
        description="client provider value",
    )
    script("window.__solarix_oldRoot = document.querySelector('#app > *'); window.__solarix_oldButton = document.querySelector('button'); window.__solarix_oldP = document.querySelector('p'); return true;")

    client_source.write_text(client_source.read_text().replace('const SOLARIX_CLIENT_GENERATION: &str = "one"', 'const SOLARIX_CLIENT_GENERATION: &str = "two"'))
    wait_until(
        "return document.querySelector('#app')?.dataset.solarixClientGeneration === 'two' && window.__solarix_last_dev_event?.type === 'hmr' && window.__solarix_last_dev_event?.payload?.hmr === true",
        description="root HMR replacement",
    )
    if script("return window.__solarix_oldRoot.isConnected") is not False:
        raise SystemExit("old root remained connected after HMR")
    script("window.__solarix_oldButton.click()")
    time.sleep(0.3)
    if script("return window.__solarix_oldP.textContent") != "1":
        raise SystemExit("old listener or effect still ran after HMR disposal")
    if script("return document.querySelector('p')?.textContent") != "0":
        raise SystemExit("new root was not reset after HMR")
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '1' && document.body.innerText.includes('active')",
        timeout=10,
        description="new-root listener/range interaction",
    )

    # Introduce a syntax error: the overlay must appear with safe structured text
    # while the previous application remains interactive underneath it.
    original_source = app_source.read_text()
    app_source.write_text(original_source.replace("</div>", "</broken>"))
    wait_until(
        """const overlay = document.getElementById('solarix-dev-overlay');
        const text = overlay?.textContent || '';
        return Boolean(overlay && document.getElementById('solarix-dev-error-text') && overlay.querySelector('button')
            && text.includes('compiler') && text.includes('src/app.rs') && text.includes('E-MISMATCHED_TAG')
            && text.includes('</broken>'));""",
        description="compiler diagnostic overlay",
    )
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '2' && document.getElementById('solarix-dev-overlay') !== null",
        timeout=10,
        description="active app interaction during failed build",
    )

    # Fix the source: SSR-affecting change reloads after a new healthy child.
    script("sessionStorage.setItem('solarix-e2e-recovery', 'pending'); return true;")
    app_source.write_text(original_source)
    wait_until(
        "return document.getElementById('solarix-dev-overlay') === null && document.querySelector('#app')?.dataset.solarixClientGeneration === 'two' && sessionStorage.getItem('solarix-e2e-recovery') === 'pending' && performance.getEntriesByType('navigation')[0]?.type === 'reload'",
        description="reload recovery after compiler error",
    )
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '1' && document.body.innerText.includes('active')",
        timeout=10,
        description="recovered app interaction",
    )

    # A failed HMR transaction falls back to a full reload of the newest good generation.
    script("sessionStorage.setItem('solarix-e2e-hmr-fallback', 'pending'); window.__solarix_force_hmr_failure = true; return true;")
    client_source.write_text(client_source.read_text().replace('const SOLARIX_CLIENT_GENERATION: &str = "two"', 'const SOLARIX_CLIENT_GENERATION: &str = "three"'))
    wait_until(
        "return document.getElementById('solarix-dev-overlay') === null && document.querySelector('#app')?.dataset.solarixClientGeneration === 'three' && sessionStorage.getItem('solarix-e2e-hmr-fallback') === 'pending' && performance.getEntriesByType('navigation')[0]?.type === 'reload'",
        description="HMR failure fallback reload",
    )
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '1' && document.body.innerText.includes('active')",
        timeout=10,
        description="fallback app interaction",
    )
finally:
    request("DELETE", f"/session/{session_id}")
PY
then
    echo "browser gate failed; development server log:" >&2
    cat "$work_root/server.log" >&2 || true
    echo "browser gate failed; chromedriver log:" >&2
    cat "$work_root/driver.log" >&2 || true
    exit 1
fi

echo "solarix v0.3.0 browser HMR gate passed"