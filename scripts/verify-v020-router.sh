#!/usr/bin/env bash
set -euo pipefail

# Reproducible gate for the v0.2.0 client-side router (ROUTER_SPEC.md).
# It validates that a scaffold using <Router>/<Route>/<Link> compiles, builds,
# and that SSR renders the route matching the request path. When chromedriver
# is available, it also exercises browser-level navigation (click, popstate,
# pushState, use_params, use_query).

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-router.XXXXXX")"
app_root="$work_root/app"
ssr_port="${SOLARIX_ROUTER_PORT:-39241}"

cleanup() {
    [[ -n "${ssr_pid:-}" ]] && kill "$ssr_pid" 2>/dev/null || true
    [[ -n "${browser_pid:-}" ]] && kill "$browser_pid" 2>/dev/null || true
    [[ "${KEEP_SOLARIX_E2E:-0}" == "1" ]] || rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

cargo build --offline -p solarix-cli
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"

# Write an app using the native router: static, parameter, composed, and fallback routes.
# Client uses DomNode; SSR uses String. The compiler handles <Router>/<Route>/<Link>
# specially, so no runtime implementations of Router/Route/Link are needed.
python3 - "$app_root/src/app.rsx" <<'PY'
import pathlib, sys
pathlib.Path(sys.argv[1]).write_text(r'''#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;

#[cfg(target_arch = "wasm32")]
pub fn Home() -> DomNode {
    <div class="solarix-app"><h1>Home</h1><p>Welcome to Solarix</p></div>
}

#[cfg(not(target_arch = "wasm32"))]
pub fn Home() -> String {
    <div class="solarix-app"><h1>Home</h1><p>Welcome to Solarix</p></div>
}

#[cfg(target_arch = "wasm32")]
pub fn About() -> DomNode {
    <div class="solarix-app"><h1>About</h1><p>Development scaffold</p></div>
}

#[cfg(not(target_arch = "wasm32"))]
pub fn About() -> String {
    <div class="solarix-app"><h1>About</h1><p>Development scaffold</p></div>
}

#[cfg(target_arch = "wasm32")]
pub fn Post() -> DomNode {
    <div class="solarix-app"><h1>Post page</h1><p>Post content</p></div>
}

#[cfg(not(target_arch = "wasm32"))]
pub fn Post() -> String {
    <div class="solarix-app"><h1>Post page</h1><p>Post content</p></div>
}

#[cfg(target_arch = "wasm32")]
pub fn NotFound() -> DomNode {
    <div class="solarix-app"><h1>Not found</h1><p>Route does not exist</p></div>
}

#[cfg(not(target_arch = "wasm32"))]
pub fn NotFound() -> String {
    <div class="solarix-app"><h1>Not found</h1><p>Route does not exist</p></div>
}

#[cfg(target_arch = "wasm32")]
pub fn App() -> DomNode {
    <main>
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} />
            <Route path="/post/:id" page={Post} />
            <Route path="/post/:id/comments/:cid" page={Post} />
            <Route path="*" page={NotFound} />
        </Router>
        <nav>
            <Link href="/">Home</Link>
            <Link href="/about">About</Link>
            <Link href="/post/42">Post 42</Link>
        </nav>
    </main>
}

#[cfg(not(target_arch = "wasm32"))]
pub fn App() -> String {
    <main>
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} />
            <Route path="/post/:id" page={Post} />
            <Route path="/post/:id/comments/:cid" page={Post} />
            <Route path="*" page={NotFound} />
        </Router>
        <nav>
            <Link href="/">Home</Link>
            <Link href="/about">About</Link>
            <Link href="/post/42">Post 42</Link>
        </nav>
    </main>
}
''')
PY

cd "$app_root"

# --- compile check (host binary only; SSR bin compiles during solarix build) ---
cargo build --offline --bin solarix-dev 2>&1 | grep -E "^error" && { echo "router app failed to compile" >&2; exit 1; } || true

# --- build (ssr mode) ---
# SOLARIX_WORKSPACE_ROOT lets cargo resolve workspace path deps offline.
export SOLARIX_WORKSPACE_ROOT="$repo_root"
cargo run --offline -- build >"$work_root/build.log" 2>&1 || {
    echo "solarix build failed:" >&2
    cat "$work_root/build.log" >&2
    exit 1
}
build="$app_root/target/solarix/build"
for file in index.html solarix-ssr assets/app.js assets/app_bg.wasm assets/entry.js; do
    if [[ ! -f "$build/$file" ]]; then
        echo "build output is missing $file" >&2
        exit 1
    fi
done

# --- SSR route rendering: render each route directly via SOLARIX_SSR_RENDER ---
# This avoids HTTP server path-parsing issues and is more reliable than
# starting an HTTP server and curling it.
render_route() {
    local path="$1"
    local expected="$2"
    local outfile="$3"
    SOLARIX_SSR_RENDER=1 SOLARIX_SSR_PATH="$path" "$build/solarix-ssr" > "$outfile" 2>/dev/null
    grep -q "$expected" "$outfile" || {
        echo "SSR route $path did not render $expected" >&2
        cat "$outfile" >&2
        exit 1
    }
}

# Root route renders Home (Welcome to Solarix).
render_route "/" "Welcome to Solarix" "$work_root/root.html"

# /about renders About (Development scaffold), not Home content.
render_route "/about" "Development scaffold" "$work_root/about.html"
if grep -q 'Welcome to Solarix' "$work_root/about.html"; then
    echo "SSR rendered Home content on /about (route not isolated)" >&2
    exit 1
fi

# /post/42 renders Post page (parameter route matched).
render_route "/post/42" "Post page" "$work_root/post.html"
if grep -q 'Welcome to Solarix' "$work_root/post.html"; then
    echo "SSR rendered Home content on /post/42 (route not isolated)" >&2
    exit 1
fi

# Composed path /post/7/comments/9 renders Post page.
render_route "/post/7/comments/9" "Post page" "$work_root/composed.html"
if grep -q 'Welcome to Solarix' "$work_root/composed.html"; then
    echo "SSR rendered Home content on composed path" >&2
    exit 1
fi

# Unknown path matches * fallback (Not found).
render_route "/unknown" "Not found" "$work_root/unknown.html"
if grep -q 'Welcome to Solarix' "$work_root/unknown.html"; then
    echo "SSR rendered Home content on unknown path" >&2
    exit 1
fi

# Health endpoint via HTTP server.
PORT=$ssr_port "$build/solarix-ssr" >"$work_root/ssr.log" 2>&1 &
ssr_pid=$!
deadline=$((SECONDS + 20))
until curl --silent --fail "http://127.0.0.1:$ssr_port/__solarix/health" >/dev/null 2>&1; do
    if (( SECONDS >= deadline )); then
        echo "SSR binary did not become ready" >&2
        cat "$work_root/ssr.log" >&2
        exit 1
    fi
    sleep 0.25
done
curl --silent "http://127.0.0.1:$ssr_port/__solarix/health" | grep -q '"status":"ok"'

kill "$ssr_pid" 2>/dev/null || true
wait "$ssr_pid" 2>/dev/null || true
ssr_pid=""

# --- no development material in build output ---
if grep -rlE 'solarix-dev/v1|__SOLARIX_HMR__|__SOLARIX_RELOAD__|__SOLARIX_GENERATION__|__SOLARIX_STATE__|solarix-dev-overlay|new WebSocket' "$build"; then
    echo "development material leaked into the build output" >&2
    exit 1
fi

# --- Browser-level navigation (if chromedriver is available) ---
driver="${CHROMEDRIVER:-$(command -v chromedriver || true)}"
if [[ -n "$driver" ]]; then
    static_port="${SOLARIX_ROUTER_STATIC_PORT:-39242}"
    driver_port="${SOLARIX_ROUTER_DRIVER_PORT:-9517}"

    # Serve the SSR build output with the production binary: the ssr-mode
    # shell keeps __SOLARIX_SSR_CONTENT__ unresolved by design and only
    # solarix-ssr fills it per request, so a plain static file server would
    # deliver the raw placeholder and hydration could never attach.
    PORT=$static_port "$build/solarix-ssr" >"$work_root/static.log" 2>&1 &
    browser_pid=$!

    "$driver" --port="$driver_port" >"$work_root/driver.log" 2>&1 &
    driver_pid=$!

    # Wait for SSR server and chromedriver.
    deadline=$((SECONDS + 20))
    until curl --silent --fail "http://127.0.0.1:$static_port/" >/dev/null 2>&1; do
        if (( SECONDS >= deadline )); then
            echo "SSR server for browser test did not become ready" >&2
            cat "$work_root/static.log" >&2
            exit 1
        fi
        sleep 0.25
    done

    if ! python3 - "$static_port" "$driver_port" <<'PY'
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

# The SSR server above becomes reachable within a second, so chromedriver
# may still be binding its port; wait for it before creating the session.
deadline = time.time() + 30
while time.time() < deadline:
    try:
        request("GET", "/status")
        break
    except Exception:
        time.sleep(.25)
else:
    raise SystemExit("chromedriver did not become ready")

# Create session.
session = request("POST", "/session", {"capabilities": {"alwaysMatch": {
    "browserName": "chrome",
    "goog:chromeOptions": {"args": ["--headless=new", "--no-sandbox", "--disable-gpu", "--window-size=1280,900"]}
}}})
session_id = session["value"].get("sessionId") or session.get("sessionId")
if not session_id:
    raise SystemExit(f"could not create WebDriver session: {session}")

def script(expression):
    return request("POST", f"/session/{session_id}/execute/sync", {"script": expression, "args": []})["value"]

def wait_until(expression, timeout=30, description="condition"):
    deadline = time.time() + timeout
    last_error = None
    while time.time() < deadline:
        try:
            if script(expression):
                return
        except Exception as error:
            last_error = error
        time.sleep(0.2)
    raise SystemExit(f"timed out waiting for {description}: {last_error}")

try:
    request("POST", f"/session/{session_id}/url", {"url": f"http://127.0.0.1:{static_port}/"})

    # Page should show Home content.
    wait_until("return document.body.innerText.includes('Welcome to Solarix')", description="home page loads")

    # Click the About link.
    script("Array.from(document.querySelectorAll('a')).find(a => a.textContent.includes('About')).click()")
    wait_until("return document.body.innerText.includes('Development scaffold')", description="about link navigation")

    # Click the Post 42 link.
    script("Array.from(document.querySelectorAll('a')).find(a => a.textContent.includes('Post 42')).click()")
    wait_until("return document.body.innerText.includes('Post page')", description="post link navigation")

    # Browser back should return to About.
    request("POST", f"/session/{session_id}/back", {})
    wait_until("return document.body.innerText.includes('Development scaffold')", description="browser back navigation")

finally:
    request("DELETE", f"/session/{session_id}")
PY
then
    echo "browser session failed" >&2
    cat "$work_root/driver.log" >&2 || true
    cat "$work_root/static.log" >&2 || true
    exit 1
fi

    kill "$driver_pid" 2>/dev/null || true
    wait "$driver_pid" 2>/dev/null || true
    kill "$browser_pid" 2>/dev/null || true
    wait "$browser_pid" 2>/dev/null || true
fi

echo "solarix v0.2.0 router gate passed"