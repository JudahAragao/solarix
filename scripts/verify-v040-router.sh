#!/usr/bin/env bash
set -euo pipefail

# Reproducible gate for the v0.4.0 client-side router (ROUTER_SPEC.md).
# It validates that a scaffold using <Router>/<Route>/<Link> compiles, builds,
# renders the matching SSR route, hydrates in a real browser, supports params,
# query strings, pushState, popstate, scroll restoration, client guards, and
# page disposal, and serves route-like paths through the development SPA
# fallback.

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v030-router.XXXXXX")"
app_root="$work_root/app"
ssr_port="${SOLARIX_ROUTER_PORT:-39241}"
dev_port="${SOLARIX_ROUTER_DEV_PORT:-39243}"
driver_port="${SOLARIX_ROUTER_DRIVER_PORT:-9517}"
ssr_pid=""
dev_pid=""
driver_pid=""

cleanup() {
    [[ -n "${driver_pid:-}" ]] && kill "$driver_pid" 2>/dev/null || true
    [[ -n "${ssr_pid:-}" ]] && kill "$ssr_pid" 2>/dev/null || true
    [[ -n "${dev_pid:-}" ]] && kill "$dev_pid" 2>/dev/null || true
    [[ -n "${driver_pid:-}" ]] && wait "$driver_pid" 2>/dev/null || true
    [[ -n "${ssr_pid:-}" ]] && wait "$ssr_pid" 2>/dev/null || true
    [[ -n "${dev_pid:-}" ]] && wait "$dev_pid" 2>/dev/null || true
    [[ "${KEEP_SOLARIX_E2E:-0}" == "1" ]] || rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

cargo build --offline -p cargo-solarix
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"

# Write an app using the native router: static, parameter, composed, scroll,
# guarded, login, and fallback routes. Client-only hooks live in target-gated
# helpers so the single markup template keeps identical client/SSR slot IDs.
python3 - "$app_root/src/app.rs" <<'PY'
import pathlib, sys
pathlib.Path(sys.argv[1]).write_text(r'''#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;

#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;

use solarix::prelude::*;
use solarix::rsx;
use std::cell::Cell;

thread_local! {
    static AUTH_ALLOWED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PROBE: std::cell::RefCell<Option<(solarix::prelude::ReadSignal<i32>, solarix::prelude::WriteSignal<i32>)>> = const { std::cell::RefCell::new(None) };
}

fn require_auth() -> Option<&'static str> {
    if AUTH_ALLOWED.with(|allowed| allowed.get()) {
        None
    } else {
        Some("/login")
    }
}

#[cfg(target_arch = "wasm32")]
fn probe_state() -> (solarix::prelude::ReadSignal<i32>, solarix::prelude::WriteSignal<i32>) {
    PROBE.with(|cell| {
        let mut cell = cell.borrow_mut();
        if let Some((read, write)) = cell.as_ref() {
            return (read.clone(), write.clone());
        }
        let (read, write) = solarix::prelude::create_signal(0_i32);
        *cell = Some((read.clone(), write.clone()));
        (read, write)
    })
}

#[cfg(target_arch = "wasm32")]
fn about_probe_value() -> i32 {
    let (read, _write) = probe_state();
    read.get()
}

#[cfg(not(target_arch = "wasm32"))]
fn about_probe_value() -> i32 {
    0
}

#[cfg(target_arch = "wasm32")]
fn trigger_probe() {
    PROBE.with(|cell| {
        if let Some((_read, write)) = cell.borrow().as_ref() {
            write.update(|value| *value += 1);
        }
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn trigger_probe() {}

#[cfg(target_arch = "wasm32")]
fn toggle_auth() {
    AUTH_ALLOWED.with(|allowed| allowed.set(!allowed.get()));
}

#[cfg(not(target_arch = "wasm32"))]
fn toggle_auth() {}

#[cfg(target_arch = "wasm32")]
fn mark_listener() {
    if let Some(body) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.body())
    {
        let _ = body.set_attribute("data-listener", "fired");
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn mark_listener() {}

#[cfg(target_arch = "wasm32")]
fn post_summary() -> String {
    let params = solarix::prelude::use_params();
    let query = solarix::prelude::use_query();
    let id = params.get("id").map(String::as_str).unwrap_or("");
    let a = query.get("a").map(String::as_str).unwrap_or("");
    format!("id={id} a={a}")
}

#[cfg(not(target_arch = "wasm32"))]
fn post_summary() -> String {
    let path = solarix_ssr::current_router_path();
    let id = solarix_ssr::match_route("/post/:id", &path)
        .or_else(|| solarix_ssr::match_route("/post/:id/comments/:cid", &path))
        .and_then(|params| params.get("id").cloned())
        .unwrap_or_default();
    format!("id={id} a=")
}

#[allow(non_snake_case)]
pub fn Home() -> DomNode {
    rsx! {
    <div class="solarix-app">
        <h1>Home</h1>
        <p>Welcome to Solarix</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn About() -> DomNode {
    rsx! {
    <div class="solarix-app">
        <h1>About</h1>
        <p>Development scaffold</p>
        <button id="dispose-button" onClick={move |_event| mark_listener()}>Mark</button>
        <p id="probe-effect">{about_probe_value()}</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn Post() -> DomNode {
    let summary = post_summary();
    rsx! {
    <div class="solarix-app">
        <h1>Post page</h1>
        <p id="post-params">{summary.clone()}</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn ScrollPage() -> DomNode {
    rsx! {
    <div class="solarix-app" style="height: 3000px">
        <h1>Scroll page</h1>
        <p>Scroll content</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn Login() -> DomNode {
    rsx! {
    <div class="solarix-app">
        <h1>Login page</h1>
        <p>Sign in required</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn Dashboard() -> DomNode {
    rsx! {
    <div class="solarix-app">
        <h1>Dashboard page</h1>
        <p>Private content</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn NotFound() -> DomNode {
    rsx! {
    <div class="solarix-app">
        <h1>Not found</h1>
        <p>Route does not exist</p>
    </div>
    }
}

#[allow(non_snake_case)]
pub fn App() -> DomNode {
    rsx! {
    <main>
        <Router>
            <Route path="/" page={Home} />
            <Route path="/about" page={About} />
            <Route path="/post/:id" page={Post} />
            <Route path="/post/:id/comments/:cid" page={Post} />
            <Route path="/scroll" page={ScrollPage} scroll={true} />
            <Route path="/dashboard" page={Dashboard} guard={require_auth} />
            <Route path="/login" page={Login} />
            <Route path="*" page={NotFound} />
        </Router>
        <nav>
            <Link href="/">Home</Link>
            <Link href="/about">About</Link>
            <Link href="/post/42">Post 42</Link>
            <Link href="/post/42?a=hello">Post query</Link>
            <Link href="/scroll">Scroll</Link>
            <Link href="/dashboard">Dashboard</Link>
        </nav>
        <button id="toggle-auth" onClick={move |_event| toggle_auth()}>Toggle auth</button>
        <button id="probe-trigger" onClick={move |_event| trigger_probe()}>Probe</button>
    </main>
    }
}
''')
PY

cd "$app_root"

export SOLARIX_WORKSPACE_ROOT="$repo_root"

# --- compile check (host binary and both generated targets) ---
cargo build --offline --bin solarix-dev >"$work_root/dev-build.log" 2>&1 || {
    echo "router app failed to compile" >&2
    cat "$work_root/dev-build.log" >&2
    exit 1
}

# --- build (ssr mode) ---
cargo run --offline -- build >"$work_root/build.log" 2>&1 || {
    echo "cargo solarix build failed:" >&2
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

# /post/42 renders Post page with the captured parameter.
render_route "/post/42" "id=42" "$work_root/post.html"
if grep -q 'Welcome to Solarix' "$work_root/post.html"; then
    echo "SSR rendered Home content on /post/42 (route not isolated)" >&2
    exit 1
fi

# Composed path /post/7/comments/9 renders Post page with id=7.
render_route "/post/7/comments/9" "id=7" "$work_root/composed.html"
if grep -q 'Welcome to Solarix' "$work_root/composed.html"; then
    echo "SSR rendered Home content on composed path" >&2
    exit 1
fi

# Guarded route redirects to the declared login route on the server.
render_route "/dashboard" "Login page" "$work_root/dashboard.html"
if grep -q 'Dashboard page' "$work_root/dashboard.html"; then
    echo "SSR rendered the guarded Dashboard page without an allowed guard" >&2
    exit 1
fi

# Unknown path matches * fallback (Not found).
render_route "/unknown" "Not found" "$work_root/unknown.html"
if grep -q 'Welcome to Solarix' "$work_root/unknown.html"; then
    echo "SSR rendered Home content on unknown path" >&2
    exit 1
fi

# --- development server SPA fallback ---
"$app_root/target/debug/solarix-dev" --port "$dev_port" >"$work_root/dev.log" 2>&1 &
dev_pid=$!
deadline=$((SECONDS + 180))
until curl --silent --fail "http://127.0.0.1:$dev_port/__solarix/manifest.json" >"$work_root/dev-manifest.json" 2>/dev/null; do
    if (( SECONDS >= deadline )); then
        echo "development server did not become ready" >&2
        cat "$work_root/dev.log" >&2 || true
        exit 1
    fi
    sleep 0.25
done
grep -q '"protocol":"solarix-dev/v1"' "$work_root/dev-manifest.json" || {
    echo "development manifest does not declare solarix-dev/v1" >&2
    exit 1
}

spa_check() {
    local path="$1"
    local expected="$2"
    local status
    status="$(curl --silent --output "$work_root/spa.out" --write-out '%{http_code}' "http://127.0.0.1:$dev_port$path")"
    if [[ "$status" != "200" ]]; then
        echo "development SPA fallback for $path returned $status" >&2
        exit 1
    fi
    grep -q "$expected" "$work_root/spa.out" || {
        echo "development SPA fallback for $path did not render $expected" >&2
        cat "$work_root/spa.out" >&2
        exit 1
    }
}

spa_check "/" "Welcome to Solarix"
spa_check "/about" "Development scaffold"
spa_check "/post/42" "Post page"
spa_check "/unknown" "Not found"

for path in "/Cargo.toml" "/__solarix/nope"; do
    status="$(curl --silent --output /dev/null --write-out '%{http_code}' "http://127.0.0.1:$dev_port$path")"
    if [[ "$status" != "404" ]]; then
        echo "development server must return 404 for $path, got $status" >&2
        exit 1
    fi
done
status="$(curl --silent --output /dev/null --write-out '%{http_code}' "http://127.0.0.1:$dev_port/favicon.svg")"
if [[ "$status" != "200" ]]; then
    echo "development server must serve public assets, got $status for /favicon.svg" >&2
    exit 1
fi

kill "$dev_pid" 2>/dev/null || true
wait "$dev_pid" 2>/dev/null || true
dev_pid=""

# --- no development material in build output ---
if grep -rlE 'solarix-dev/v1|__SOLARIX_HMR__|__SOLARIX_RELOAD__|__SOLARIX_GENERATION__|__solarix-state|solarix-dev-overlay|new WebSocket' "$build"; then
    echo "development material leaked into the build output" >&2
    exit 1
fi

# --- Browser-level router behavior (if chromedriver is available) ---
driver="${CHROMEDRIVER:-$(command -v chromedriver || true)}"
if [[ -z "$driver" ]]; then
    echo "chromedriver is required for the router gate" >&2
    exit 1
fi

# Serve the SSR build output with the production binary: the ssr-mode shell
# keeps __SOLARIX_SSR_CONTENT__ unresolved by design and only solarix-ssr
# fills it per request.
PORT="$ssr_port" "$build/solarix-ssr" >"$work_root/ssr.log" 2>&1 &
ssr_pid=$!
"$driver" --port="$driver_port" >"$work_root/driver.log" 2>&1 &
driver_pid=$!

deadline=$((SECONDS + 60))
until curl --silent --fail "http://127.0.0.1:$ssr_port/__solarix/health" >/dev/null 2>&1; do
    if (( SECONDS >= deadline )); then
        echo "SSR server for browser test did not become ready" >&2
        cat "$work_root/ssr.log" >&2 || true
        exit 1
    fi
    sleep 0.25
done

if ! python3 - "$ssr_port" "$driver_port" <<'PY'
import json, sys, time, urllib.request

server_port = int(sys.argv[1])
driver_port = int(sys.argv[2])
base = f"http://127.0.0.1:{driver_port}"

def request(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method,
        headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=15) as response:
        return json.loads(response.read())

def assert_true(value, message):
    if not value:
        raise SystemExit(message)

# chromedriver may still be binding its port; wait for it.
deadline = time.time() + 60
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

def goto(path):
    request("POST", f"/session/{session_id}/url", {"url": f"http://127.0.0.1:{server_port}{path}"})

def click_link(label):
    script(
        "const link = Array.from(document.querySelectorAll('a')).find((item) => item.textContent.trim() === "
        + json.dumps(label)
        + "); if (!link) throw new Error('missing link ' + "
        + json.dumps(label)
        + "); link.click(); return true;"
    )

try:
    # --- root hydration, Link pushState and no full reload ---
    goto("/")
    wait_until("return document.body.innerText.includes('Welcome to Solarix')", description="home page renders")
    wait_until(
        "return document.querySelector('[data-solarix-hydrated=\"solarix:v1\"]') !== null",
        description="root hydration completes",
    )
    assert_true(
        script("return document.querySelector('#app')?.dataset.solarixClientGeneration === 'one'"),
        "client generation was not attached to the hydrated root",
    )
    assert_true(
        script("return document.querySelectorAll('.solarix-app').length === 1 && document.querySelectorAll('nav a').length === 6"),
        "hydrated root has duplicate or missing nodes",
    )
    script("window.__routerMarker = 'kept'; return true;")

    history_before = script("return history.length")
    click_link("About")
    wait_until(
        "return location.pathname === '/about' && document.body.innerText.includes('Development scaffold')",
        description="About link navigation",
    )
    assert_true(
        script("return history.length") == history_before + 1,
        "Link navigation did not push a history entry",
    )
    assert_true(
        script("return window.__routerMarker") == "kept",
        "Link navigation performed a full page reload",
    )

    # --- page replacement disposes the old page listener and effect ---
    wait_until(
        "return document.querySelector('#probe-effect')?.textContent === '0'",
        description="About probe effect mount",
    )
    script("window.__oldProbe = document.querySelector('#probe-effect'); window.__oldButton = document.querySelector('#dispose-button'); return true;")
    click_link("Home")
    wait_until(
        "return location.pathname === '/' && document.body.innerText.includes('Welcome to Solarix')",
        description="navigation back to Home",
    )
    assert_true(
        script("return document.querySelector('#probe-effect') === null && document.querySelector('#dispose-button') === null"),
        "old page nodes remained in the active document",
    )
    script("window.__oldButton.click(); return true;")
    time.sleep(0.15)
    assert_true(
        script("return document.body.getAttribute('data-listener')") is None,
        "old page listener was still active after page replacement",
    )
    script("document.querySelector('#probe-trigger').click(); return true;")
    time.sleep(0.3)
    assert_true(
        script("return window.__oldProbe.textContent") == "0",
        "old page effect was still active after page replacement",
    )

    # --- params, query string, and pushState for query links ---
    history_before = script("return history.length")
    click_link("Post query")
    wait_until(
        "return location.pathname === '/post/42' && location.search === '?a=hello' && document.querySelector('#post-params')?.textContent === 'id=42 a=hello'",
        description="query route params and query",
    )
    assert_true(
        script("return history.length") == history_before + 1,
        "query Link navigation did not push a history entry",
    )
    assert_true(
        script("return window.__routerMarker") == "kept",
        "query Link navigation performed a full page reload",
    )

    # --- popstate back/forward, including restored query string ---
    request("POST", f"/session/{session_id}/back", {})
    wait_until(
        "return location.pathname === '/' && document.body.innerText.includes('Welcome to Solarix')",
        description="back to Home",
    )
    request("POST", f"/session/{session_id}/forward", {})
    wait_until(
        "return location.pathname === '/post/42' && location.search === '?a=hello' && document.querySelector('#post-params')?.textContent === 'id=42 a=hello'",
        description="forward to query route",
    )
    request("POST", f"/session/{session_id}/back", {})
    wait_until(
        "return location.pathname === '/' && document.body.innerText.includes('Welcome to Solarix')",
        description="back to Home again",
    )
    click_link("About")
    wait_until(
        "return location.pathname === '/about' && document.body.innerText.includes('Development scaffold')",
        description="About link after popstate",
    )
    click_link("Post 42")
    wait_until(
        "return location.pathname === '/post/42' && location.search === '' && document.querySelector('#post-params')?.textContent === 'id=42 a='",
        description="plain Post 42 link",
    )
    request("POST", f"/session/{session_id}/back", {})
    wait_until(
        "return location.pathname === '/about' && document.body.innerText.includes('Development scaffold')",
        description="browser back returns to About",
    )

    # --- client guard redirects before mounting and allows after toggle ---
    click_link("Home")
    wait_until(
        "return location.pathname === '/' && document.body.innerText.includes('Welcome to Solarix')",
        description="Home before guard check",
    )
    history_before = script("return history.length")
    click_link("Dashboard")
    wait_until(
        "return location.pathname === '/login' && document.body.innerText.includes('Login page') && !document.body.innerText.includes('Dashboard page')",
        description="client guard redirect",
    )
    assert_true(
        script("return history.length") == history_before + 1,
        "guard redirect did not push exactly one history entry",
    )
    script("document.querySelector('#toggle-auth').click(); return true;")
    click_link("Dashboard")
    wait_until(
        "return location.pathname === '/dashboard' && document.body.innerText.includes('Dashboard page')",
        description="guard allows navigation after toggle",
    )

    # --- opt-in scroll restoration ---
    click_link("Scroll")
    wait_until(
        "return location.pathname === '/scroll' && document.body.innerText.includes('Scroll page')",
        description="scroll route",
    )
    script("window.scrollTo(0, 700); return true;")
    wait_until("return window.scrollY >= 600", timeout=10, description="scroll position set")
    click_link("About")
    wait_until(
        "return location.pathname === '/about' && document.body.innerText.includes('Development scaffold')",
        description="leave scroll route",
    )
    click_link("Scroll")
    wait_until(
        "return location.pathname === '/scroll' && document.body.innerText.includes('Scroll page')",
        description="return to scroll route",
    )
    wait_until(
        "return Math.abs(window.scrollY - 700) <= 50",
        timeout=10,
        description="scroll position restored",
    )

    # --- direct route load: SSR route rendering plus hydration parity ---
    goto("/post/42?a=hello")
    wait_until(
        "return document.querySelector('[data-solarix-hydrated=\"solarix:v1\"]') !== null",
        description="direct route hydration",
    )
    wait_until(
        "return location.pathname === '/post/42' && location.search === '?a=hello' && document.querySelectorAll('#post-params').length === 1 && document.querySelector('#post-params')?.textContent === 'id=42 a=hello'",
        description="direct route params and query after hydration",
    )
    assert_true(
        script("return document.querySelectorAll('.solarix-app').length === 1 && document.querySelectorAll('nav a').length === 6"),
        "direct route hydration produced duplicate or missing nodes",
    )
    script("window.__routerMarker = 'direct'; return true;")
    history_before = script("return history.length")
    click_link("About")
    wait_until(
        "return location.pathname === '/about' && document.body.innerText.includes('Development scaffold')",
        description="client navigation after direct route hydration",
    )
    assert_true(
        script("return window.__routerMarker") == "direct",
        "navigation after direct hydration performed a full page reload",
    )
    assert_true(
        script("return history.length") == history_before + 1,
        "navigation after direct hydration did not push a history entry",
    )

    # --- SSR guard redirect on a direct load ---
    goto("/dashboard")
    wait_until(
        "return location.pathname === '/login' && document.body.innerText.includes('Login page') && !document.body.innerText.includes('Dashboard page')",
        description="SSR guard redirect and client redirect",
    )
    wait_until(
        "return document.querySelector('[data-solarix-hydrated=\"solarix:v1\"]') !== null",
        description="guarded route hydration",
    )
finally:
    request("DELETE", f"/session/{session_id}")
PY
then
    echo "browser session failed" >&2
    cat "$work_root/driver.log" >&2 || true
    cat "$work_root/ssr.log" >&2 || true
    exit 1
fi

kill "$driver_pid" 2>/dev/null || true
wait "$driver_pid" 2>/dev/null || true
driver_pid=""
kill "$ssr_pid" 2>/dev/null || true
wait "$ssr_pid" 2>/dev/null || true
ssr_pid=""

echo "solarix v0.4.0 router gate passed"
