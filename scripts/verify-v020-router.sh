#!/usr/bin/env bash
set -euo pipefail

# Reproducible gate for the v0.2.0 client-side router (ROUTER_SPEC.md).
# It validates that a scaffold using <Router>/<Route>/<Link> compiles, builds,
# and that SSR renders the route matching the request path. Browser-level
# navigation (click, popstate, pushState) is exercised by the browser E2E
# gate once a chromedriver-capable variant is added; this gate covers the
# compile, build, and SSR contract.

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-router.XXXXXX")"
app_root="$work_root/app"

cleanup() {
    [[ "${KEEP_SOLARIX_E2E:-0}" == "1" ]] || rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

cargo build --offline -p solarix-cli
SOLARIX_WORKSPACE_ROOT="$repo_root" "$repo_root/target/debug/solarix" new "$app_root"

# Write an app using the native router: static, parameter, and fallback routes.
python3 - "$app_root/src/app.rsx" <<'PY'
import pathlib, sys
pathlib.Path(sys.argv[1]).write_text(r'''#[cfg(target_arch = "wasm32")]
use solarix::dom::DomNode;
#[cfg(not(target_arch = "wasm32"))]
use solarix_ssr::TrustedHtml;

#[cfg(target_arch = "wasm32")]
type PageOut = DomNode;
#[cfg(not(target_arch = "wasm32"))]
type PageOut = TrustedHtml;

pub struct RouteProps {
    pub path: &'static str,
    pub page: fn() -> PageOut,
}

pub struct LinkProps {
    pub href: &'static str,
}

pub fn Router() -> PageOut {
    unimplemented!("router runtime provided by solarix::router")
}

pub fn Route(_props: RouteProps) -> PageOut {
    unimplemented!("router runtime provided by solarix::router")
}

pub fn Link(_props: LinkProps) -> PageOut {
    unimplemented!("router runtime provided by solarix::router")
}

pub fn Home() -> PageOut {
    PageOut::from_text("Home")
}

pub fn About() -> PageOut {
    PageOut::from_text("About")
}

pub fn Post() -> PageOut {
    PageOut::from_text("Post")
}

pub fn NotFound() -> PageOut {
    PageOut::from_text("Not found")
}

pub fn App() -> PageOut {
    <Router>
        <Route path="/" page={Home} />
        <Route path="/about" page={About} />
        <Route path="/post/:id" page={Post} />
        <Route path="*" page={NotFound} />
    </Router>
}
''')
PY

cd "$app_root"

# --- compile check (native host + SSR) ---
cargo build --offline 2>&1 | grep -E "^error|^warning: unused" && { echo "router app failed to compile" >&2; exit 1; } || true

# --- build (ssr mode) ---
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

# --- SSR route rendering: the binary must render only the matched route ---
PORT=39241 "$build/solarix-ssr" >"$work_root/ssr.log" 2>&1 &
ssr_pid=$!
deadline=$((SECONDS + 20))
until curl --silent --fail "http://127.0.0.1:39241/" >/dev/null 2>&1; do
    if (( SECONDS >= deadline )); then
        echo "SSR binary did not become ready" >&2
        cat "$work_root/ssr.log" >&2
        exit 1
    fi
    sleep 0.25
done

# Root route renders Home.
curl --silent "http://127.0.0.1:39241/" > "$work_root/root.html"
grep -q 'Home' "$work_root/root.html"

# /about renders About.
curl --silent "http://127.0.0.1:39241/about" > "$work_root/about.html"
grep -q 'About' "$work_root/about.html"
if grep -q 'Home' "$work_root/about.html"; then
    echo "SSR rendered Home on /about (route not isolated)" >&2
    exit 1
fi

# /post/42 renders Post (parameter route matched).
curl --silent "http://127.0.0.1:39241/post/42" > "$work_root/post.html"
grep -q 'Post' "$work_root/post.html"
if grep -q 'Home' "$work_root/post.html"; then
    echo "SSR rendered Home on /post/42 (route not isolated)" >&2
    exit 1
fi

# Unknown path without a * match would be 404 or NotFound; here * renders NotFound.
curl --silent "http://127.0.0.1:39241/unknown" > "$work_root/unknown.html"
grep -q 'Not found' "$work_root/unknown.html"

# Health endpoint.
curl --silent "http://127.0.0.1:39241/__solarix/health" | grep -q '"status":"ok"'

kill "$ssr_pid" 2>/dev/null || true
wait "$ssr_pid" 2>/dev/null || true

# --- no development material in build output ---
if grep -rlE 'solarix-dev/v1|__SOLARIX_HMR__|__SOLARIX_RELOAD__|__SOLARIX_GENERATION__|__SOLARIX_STATE__|solarix-dev-overlay|new WebSocket' "$build"; then
    echo "development material leaked into the build output" >&2
    exit 1
fi

echo "solarix v0.2.0 router gate passed"