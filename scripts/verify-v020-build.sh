#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-build.XXXXXX")"
app_root="$work_root/app"
ssr_port="${SOLARIX_BUILD_PORT:-39131}"
static_port="${SOLARIX_BUILD_STATIC_PORT:-39132}"
driver_port="${SOLARIX_BUILD_WEBDRIVER_PORT:-9516}"
server_pid=""
static_pid=""
driver_pid=""

cleanup() {
    [[ -n "$driver_pid" ]] && kill "$driver_pid" 2>/dev/null || true
    [[ -n "$static_pid" ]] && kill "$static_pid" 2>/dev/null || true
    [[ -n "$server_pid" ]] && kill "$server_pid" 2>/dev/null || true
    wait "$driver_pid" 2>/dev/null || true
    wait "$static_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    [[ "${KEEP_SOLARIX_E2E:-0}" == "1" ]] || rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

driver="${CHROMEDRIVER:-$(command -v chromedriver || true)}"
if [[ -z "$driver" ]]; then
    echo "chromedriver is required for the build gate" >&2
    exit 1
fi

cargo build --offline -p solarix-cli
"$driver" --version
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"

# A listener plus dynamic slots: the SSR output carries hydration markers and
# the browser can prove the hydrated client is interactive.
python3 - "$app_root/src" <<'PY'
import pathlib, sys
src = pathlib.Path(sys.argv[1])
(src / "app.css").write_text(".menu { color: red; }\n")
(src / "menu.rsx").write_text('''pub struct MenuProps {}\n\npub fn Menu(_props: MenuProps) -> super::AppRoot {\n    <nav class="menu">Menu</nav>\n}\n''')
(src / "app.rsx").write_text(r'''css!("app.css");
mod menu;
use menu::{Menu, MenuProps};

#[cfg(target_arch = "wasm32")]
type AppRoot = solarix::DomNode;
#[cfg(not(target_arch = "wasm32"))]
type AppRoot = String;

pub fn App() -> AppRoot {
    let (count, set_count) = create_signal(0);
    let count_text = count.clone();
    let count_range = count.clone();
    <div><Menu /><button onClick={move |_| set_count.update(|value| *value += 1)}>Click</button><p>{count_text.get()}</p>{if count_range.get() > 0 { <span>active</span> } else { <span>idle</span> }}</div>
}
''')
PY

cd "$app_root"
cargo run --offline -- build

build="$app_root/target/solarix/build"
for file in index.html solarix-ssr assets/app.js assets/app_bg.wasm assets/entry.js favicon.svg; do
    if [[ ! -f "$build/$file" ]]; then
        echo "build output is missing $file" >&2
        exit 1
    fi
done
if [[ -z "$(find "$build/assets" -path '*snippets*' -name '*.js' -print -quit)" ]]; then
    echo "build output is missing the wasm-bindgen inline snippets" >&2
    exit 1
fi
test -x "$build/solarix-ssr"

assert_no_dev_material() {
    # The production client validates the optional SSR state script whose id is
    # __SOLARIX_STATE__, so the forbidden development payload is the lowercase
    # __solarix-state script injected by solarix dev, not that production id.
    if grep -rlE 'solarix-dev/v1|__SOLARIX_HMR__|__SOLARIX_RELOAD__|__SOLARIX_GENERATION__|__solarix-state|solarix-dev-overlay|__solarix/manifest|__solarix/ws|new WebSocket' "$build"; then
        echo "development material leaked into the build output" >&2
        exit 1
    fi
}
assert_no_dev_material
grep -q '__SOLARIX_SSR_CONTENT__' "$build/index.html"
grep -q 'src="/assets/entry.js"' "$build/index.html"
grep -q '<style data-solarix-css="src/app.css">.menu { color: red; }' "$build/index.html"
grep -q 'import init, { hydrate } from "./app.js"' "$build/assets/entry.js"

# --- production SSR binary ---
PORT="$ssr_port" "$build/solarix-ssr" >"$work_root/ssr.log" 2>&1 &
server_pid=$!
deadline=$((SECONDS + 30))
until curl --silent --fail "http://127.0.0.1:$ssr_port/" >/dev/null 2>&1; do
    if (( SECONDS >= deadline )); then
        echo "production SSR binary did not become ready" >&2
        cat "$work_root/ssr.log" >&2 || true
        exit 1
    fi
    sleep 0.25
done

curl --silent "http://127.0.0.1:$ssr_port/" > "$work_root/page.html"
grep -q '<button>Click</button>' "$work_root/page.html"
if grep -q '__SOLARIX_SSR_CONTENT__' "$work_root/page.html"; then
    echo "the served page still contains the shell content token" >&2
    exit 1
fi
grep -q '<!--solarix' "$work_root/page.html"
grep -q '<style data-solarix-css="src/app.css">.menu { color: red; }' "$work_root/page.html"
grep -q '>Menu</nav>' "$work_root/page.html"
curl --silent "http://127.0.0.1:$ssr_port/__solarix/health" | grep -q '"status":"ok"'
curl --silent -X POST -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/" | grep -q '405'
curl --silent --fail -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/assets/entry.js" | grep -q '200'
curl --silent --fail -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/assets/app_bg.wasm" | grep -q '200'
curl --silent --fail -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/favicon.svg" | grep -q '200'
curl --silent -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/solarix-ssr" | grep -q '404'
curl --silent -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/Cargo.toml" | grep -q '404'
curl --silent --path-as-is -o /dev/null -w '%{http_code}' "http://127.0.0.1:$ssr_port/../Cargo.toml" | grep -q '404'
kill "$server_pid"
wait "$server_pid" 2>/dev/null || true
server_pid=""

# --- static export ---
sed -i 's/mode = "ssr"/mode = "static"/' solarix.toml
cargo run --offline -- build
if [[ -e "$build/solarix-ssr" ]]; then
    echo "static output must not ship the SSR binary" >&2
    exit 1
fi
grep -q '<button>Click</button>' "$build/index.html"
grep -q '<style data-solarix-css="src/app.css">.menu { color: red; }' "$build/index.html"
grep -q '<!--solarix' "$build/index.html"
if grep -q '__SOLARIX_SSR_CONTENT__' "$build/index.html"; then
    echo "static shell still contains the content token" >&2
    exit 1
fi
grep -q 'import init, { hydrate } from "./app.js"' "$build/assets/entry.js"
assert_no_dev_material

# --- real browser: hydration adopts the prerendered document ---
"$driver" --port="$driver_port" >"$work_root/driver.log" 2>&1 &
driver_pid=$!
(
    cd "$build"
    exec python3 -m http.server "$static_port" --bind 127.0.0.1
) >"$work_root/static.log" 2>&1 &
static_pid=$!

python3 - "$static_port" "$driver_port" <<'PY'
import json, sys, time, urllib.request

static_port = int(sys.argv[1])
driver_port = int(sys.argv[2])
base = f"http://127.0.0.1:{driver_port}"

def request(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method,
        headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=15) as response:
        return json.loads(response.read())

deadline = time.time() + 30
while time.time() < deadline:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{static_port}/", timeout=1):
            break
    except Exception:
        time.sleep(.25)
else:
    raise SystemExit("static server did not become ready")

deadline = time.time() + 30
while time.time() < deadline:
    try:
        request("GET", "/status")
        break
    except Exception:
        time.sleep(.25)
else:
    raise SystemExit("chromedriver did not become ready")

session = request("POST", "/session", {"capabilities": {"alwaysMatch": {
    "browserName": "chrome",
    "goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox", "--disable-gpu", "--window-size=1280,900"]}
}}})
session_id = session["value"].get("sessionId") or session.get("sessionId")
if not session_id:
    raise SystemExit(f"could not create WebDriver session: {session}")

def script(expression):
    return request("POST", f"/session/{session_id}/execute/sync", {"script": expression, "args": []})["value"]

def wait_until(expression, timeout=60, description="condition"):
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
    try:
        print("browser logs:", request("POST", f"/session/{session_id}/log", {"type": "browser"}), file=sys.stderr)
    except Exception as error:
        print("browser log read failed:", error, file=sys.stderr)
    raise SystemExit(f"timed out waiting for {description}: {last_error}")

try:
    request("POST", f"/session/{session_id}/url", {"url": f"http://127.0.0.1:{static_port}/"})

    # The client attached to the prerendered root through hydrate().
    wait_until(
        "return document.querySelector('#app')?.dataset.solarixClientGeneration === 'one'",
        description="static hydration attach",
    )
    # hydrate() adopts the existing nodes; mount() would have wiped the
    # prerendered SSR markers from the root.
    if not script("return document.querySelector('#app').innerHTML.includes('<!--solarix')"):
        raise SystemExit("hydration did not adopt the prerendered SSR markers")
    if not script("return document.body.innerText.includes('Click')"):
        raise SystemExit("prerendered content is missing after hydration")
    # The hydrated client wires real listeners.
    script("document.querySelector('button').click()")
    wait_until(
        "return document.querySelector('p')?.textContent === '1'",
        timeout=10,
        description="hydrated listener interaction",
    )
    # mount() and hydrate() must reject an already active root and leave the
    # hydrated DOM untouched (DOM_RUNTIME_SPEC §10).
    guards = request("POST", f"/session/{session_id}/execute/async", {
        "script": """const done = arguments[arguments.length - 1];
(async () => {
  try {
    const mod = await import('/assets/app.js');
    const before = document.querySelector('#app').innerHTML;
    let hydrateError = null;
    try { await mod.hydrate('app'); } catch (error) { hydrateError = String(error); }
    let mountError = null;
    try { await mod.mount('app'); } catch (error) { mountError = String(error); }
    done({
      hydrateError,
      mountError,
      unchanged: document.querySelector('#app').innerHTML === before,
      hydrated: document.querySelector('#app').firstElementChild?.dataset.solarixHydrated,
    });
  } catch (error) { done({ fatal: String(error) }); }
})();""",
        "args": [],
    })["value"]
    if guards.get("fatal"):
        raise SystemExit(f"active-root guard script failed: {guards}")
    if not guards.get("hydrateError") or "already active" not in guards["hydrateError"]:
        raise SystemExit(f"hydrate must reject the already active root: {guards}")
    if not guards.get("mountError") or "already active" not in guards["mountError"]:
        raise SystemExit(f"mount must reject the already active root: {guards}")
    if not guards.get("unchanged") or guards.get("hydrated") != "solarix:v1":
        raise SystemExit(f"rejected calls changed the hydrated root: {guards}")
finally:
    request("DELETE", f"/session/{session_id}")
PY

echo "solarix v0.2.0 build gate passed"
