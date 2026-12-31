# Solarix v0.2.0 — Client-Side Router Specification

**Status:** normative design for the v0.2.0 client-side router (approved approach A:
native `.rsx` components, no separate crate, no file-based routing).

## 1. Intent

Let Solarix applications render full page components per route (`/`, `/about`,
`/post/:id`) without reloading the browser, capture route parameters (`:param`),
read query strings (`?a=1&b=2`), and navigate via `<Link>` or programmatic
`navigate()`. The router lives inside the existing v0.2.0 runtime: components
run once per instance, effects update exact DOM targets, dynamic ranges swap
page content, and disposal is deterministic. There is no Virtual DOM, no
keyed reconciliation, and no state preservation between routes.

## 2. Goals

- Declare routes natively in `.rsx` with `<Router>` and `<Route path="/">`.
- Capture route path parameters (`/post/:id` → `use_params()` returns `{"id": "..."}`).
- Read the query string (`use_query()`).
- Navigate without full-page reload (`<Link href="/about">`, `navigate("/about")`).
- React to browser back/forward via `popstate`.
- SSR renders the route matching the request URL; the client hydrates and takes over.
- Page replacement disposes the old page scope and mounts the new one; no page
  state survives a route change (consistent with v0.2.0 HMR semantics).
- Development server falls back any non-asset, non-`__solarix` path to the
  `index.html` shell so direct URL loads work in client-side routing.
- Optional per-route scroll restoration (`scroll={true}`, opt-in, off by default).
- Optional per-route navigation guard (`guard` fn) with optional redirect target.

## 3. Non-goals

- Transition animations between routes (the user can implement these with CSS).
- Preserving signals, props, or DOM state when switching routes.
- Lazy-loading / code-splitting of page modules.
- Scroll restoration on by default (must be opted in per route).
- Nested routes / route trees beyond one level of `<Route>` inside `<Router>`.
- A `rsx!` macro or `for:`/`if:` directives.
- Server-side prerendering of every route at build time (only the requested
  route is rendered per SSR request).

## 4. Constraints (v0.1.0 invariants preserved)

1. `.rsx` is transformed into `.rs`; `rustc` remains the compiler. No new
   macro syntax; `<Router>`, `<Route>`, `<Link>` are ordinary custom
   components (uppercase names resolve to Rust types).
2. Components execute once per instance; signal updates do not re-run the
   component function.
3. No Virtual DOM, no tree diffing, no keyed reconciliation.
4. Each dynamic range has stable start/end anchors; page swaps use whole-range
   replacement between those anchors.
5. Effects, listeners, ranges, and child components belong to an owner scope
   with deterministic disposal.
6. Single-threaded `Rc`/`Weak`/`RefCell` reactivity; no `Send`/`Sync` promise.
7. SSR and client share the AST, slot manifest, traversal order, and marker
   semantics.
8. Hydration is strict: validate structure before activating effects/listeners.

## 5. Public syntax

### 5.1 Router and routes

```rust
<Router>
    <Route path="/" page={Home} />
    <Route path="/about" page={About} />
    <Route path="/post/:id" page={Post} />
    <Route path="/post/:id/comments/:cid" page={PostComments} />
    <Route path="*" page={NotFound} />
</Router>
```

- `<Router>` is the root routing component. Exactly one per application root.
- `<Route path="/post/:id" page={Post} />` declares a route. `path` is a static
  string literal known at compile time. `page` is a component function
  (`fn() -> DomNode` on the client, `fn() -> String`/`TrustedHtml` on SSR).
  The user defines `RouteProps` in their own code; the compiler generates an
  ordinary struct literal call, so Rust name resolution applies.
- `path="*"` matches any route not matched by an earlier `<Route>` (fallback /
  404).
- Only static string literals are accepted for `path`; dynamic path expressions
  are rejected by the compiler (`E-ROUTE-PATH-NOT-STATIC`).
- Duplicate `path` values are a compile error (`E-ROUTE-DUPLICATE-PATH`).
- `*` may only appear as the last `<Route>` child (`E-ROUTE-STAR-NOT-LAST`).

#### Optional per-route scroll restoration

```rust
<Route path="/about" page={About} scroll={true} />
```

- `scroll` defaults to `false` (no scroll saving or restoration).
- When `scroll={true}`, the router saves `window.scrollY` when leaving the
  route and restores it when entering the same route again (including browser
  back/forward via `popstate`). Restoration happens after the new page is
  mounted.
- Scroll is client-only; SSR and hydration are unaffected.

#### Optional per-route navigation guard

```rust
<Route path="/dashboard" page={Dashboard} guard={require_auth} />
<Route path="/login" page={Login} />
```

- `guard` is an ordinary Rust function with signature
  `fn() -> Option<&'static str>`.
- `None` = allow navigation to the route normally.
- `Some("/login")` = cancel navigation to the guarded route and call
  `navigate("/login")` instead (redirect to another declared route).
- The guard is evaluated **once, synchronously, before mounting** the page of
  the target route. It reads current signal values with `.get()` at that
  instant.
- The guard cannot contain `.rsx`/JSX; components are mounted, not evaluated
  as booleans. Redirect targets should be other declared `<Route>` paths; the
  runtime re-matches the target, and an undeclared target matches no route and
  leaves the range empty.

### 5.2 Hooks: function not reactive vs signal inside an effect

```rust
let params = use_params(); // e.g. {"id": "42"} for /post/42
let query = use_query();   // e.g. {"a": "1", "b": "2"} for /?a=1&b=2
navigate("/about");        // programmatic navigation
```

- `use_params()` returns a `std::collections::BTreeMap<String, String>` of
  captured path parameters for the currently matched route. Empty when no
  parameters exist.
- `use_query()` returns a `BTreeMap<String, String>` parsed from the current
  query string. Empty when there is no query string.
- `navigate(path)` calls `history.pushState`, updates the router's current path,
  and triggers a page swap. It must be called inside an effect or event handler
  (tracked context); calling it during component construction is allowed
  (schedules the navigation after mount).
- All three are client-only (WASM). Calling them in native SSR code is a
  compile-time type error (they are gated behind `#[cfg(target_arch =
  "wasm32")]`).

#### Function not reactive vs signal inside an effect (guard context)

A guard is a plain function `fn() -> Option<&'static str>`. It reads signals
with `.get()` at navigation time.

| | Plain Rust function (non-reactive) | Signal read inside an effect |
|---|---|---|
| **When it runs** | Once, synchronously, before mounting the target route. | Re-runs whenever the observed signal changes. |
| **Reactivity** | Reads current signal values at navigation instant. Not re-evaluated if the signal changes later without a new navigation. | Can re-validate continuously as the signal changes. |
| **Fit for v0.2.0** | Fits the "component runs once" model. Simple, no extra lifecycle. | Requires an active effect observing the signal, plus disposal of that effect when leaving the route. Adds lifecycle complexity. |
| **Risk** | May read a stale value if the signal changed but no new navigation was attempted. | Can trigger unwanted navigation if the signal changes while the user is on a page. |

**Recommendation:** use the plain Rust function. It reads the signal at the
moment of navigation (e.g. `auth.logged_in.get()`), which is sufficient for the
common case ("is the user logged in now?"). A signal inside an effect adds a
lifecycle the v0.2.0 router does not yet manage simply.

### 5.3 Links

```rust
<Link href="/about">About</Link>
<Link href="/post/42">Post 42</Link>
```

- `<Link href="/about">` renders an `<a>` element whose click is intercepted:
  `prevent_default()`, `pushState`, then the router navigates to the new path.
- `href` must be a static string literal (`E-LINK-HREF-NOT-STATIC`).
- Right-click, middle-click, and `Ctrl/Cmd`+click are not intercepted (browser
  default opens a new tab/window).
- Non-`<Link>` anchors (`<a href="...">` without the `Link` component) are
  ordinary links and are not intercepted.

## 6. Routing semantics

### 6.1 Route matching

Routes are matched in declaration order against `window.location.pathname`
(client) or the request path (SSR).

- Static segments must match exactly (`/about` matches only `/about`).
- Parameter segments (`:id`) capture one path segment each (no `/` inside the
  value). `/post/:id` matches `/post/42` and captures `id = "42"`; it does not
  match `/post/42/comments`.
- `*` matches any remaining path as a fallback. It must be the last route.
- Trailing slashes are significant: `/about` and `/about/` are different paths.

### 6.2 Page replacement

When the current path changes:

1. The router evaluates the new path against the declared routes in order.
2. If a route matches and its guard (if any) returns `None`, its `page`
   component is rendered into a dynamic range with stable start/end anchors
   (same mechanism as `DYNAMIC_RANGES_AND_LISTS §3`).
3. If the guard returns `Some(path)`, navigation to that route is cancelled and
   `navigate(path)` is invoked instead.
4. The previous page's scope is disposed (effects, listeners, child components,
   ranges) before the new page is mounted.
5. If no route matches and there is no `*` route, the range is left empty.
6. Page state (signals, DOM nodes, component instances) does not survive a
   route change; each page mounts fresh. Users who need persistence must store
   it themselves (e.g. `localStorage` or an external signal) and restore it on
   mount.

### 6.3 Scroll restoration

- By default (`scroll={false}` or omitted), the router does not save or
  restore scroll position.
- With `scroll={true}`, on leaving a route the router records
  `window.scrollY` keyed by the current `pathname`. On entering that route
  again (including `popstate`/browser back), after the new page is mounted,
  the router calls `window.scrollTo(0, saved_y)`.
- Scroll restoration is client-only. SSR and hydration do not participate.

### 6.4 History integration

- The router calls `history.replaceState` on initial mount so the URL matches
  the current path without a new history entry.
- `<Link>` clicks call `history.pushState(path)` then navigate.
- `navigate(path)` calls `history.pushState(path)` then navigate.
- `popstate` events (browser back/forward) trigger a navigation to
  `window.location.pathname`.
- The router reads `window.location.search` for the query string on every
  navigation.

### 6.5 Nested routes — not supported; use composed paths

True nested routes (`<Route>` inside `<Route>`) are not part of v0.2.0. To
express hierarchy, declare a full composed path as a single top-level route
and let the page component decide what to render based on `use_params()`:

```rust
<Router>
    <Route path="/post/:id/comments/:cid" page={PostComments} />
    <Route path="/post/:id" page={Post} />
</Router>
```

Inside `PostComments`, `use_params()` returns both `id` and `cid`. No nested
scopes, no nested ranges, no extra disposal ordering.

## 7. SSR and hydration

### 7.1 Server-side rendering

On the server, the router receives the request path and renders only the
matching route's page. The SSR entry point changes from

```rust
fn main() {
    if let Err(error) = App::server::serve(App()) { ... }
}
```

to a path-aware renderer:

```rust
fn main() {
    // The SSR binary is given the request path (e.g. by the production server
    // or by `solarix build`'s static prerenderer) and renders that route.
    if let Err(error) = App::server::serve_route("/post/42") { ... }
}
```

`serve_route(path)` renders the Router with that path, which matches the route
and emits only the matched page's HTML between the route range markers.

### 7.2 Hydration

The client hydrates the same HTML the server produced. The Router reads
`window.location.pathname`, finds the matching route, and hydrates the page
component inside the existing range. Hydration validates marker identity and
order before activating effects, per `SSR_HYDRATION_SPEC.md`.

The current path is not part of the hydration state payload (it comes from
`window.location` on the client and from the request path on the server), so no
additional registration is required.

## 8. Code generation

The compiler recognizes the reserved native component names and lowers them
directly to the router runtime (see §11 for the resolved decision):

- `<Router>` emits a dynamic range with stable `rsN`/`reN` anchors and builds
the runtime route table; `<Route>` children are validated statically and are
not mounted as ordinary components. Each runtime route carries
`path: &'static str`, `page: fn() -> View`, `scroll: bool`, and
`guard: Option<fn() -> Option<&'static str>>`.
  (`View = DomNode` on client, `View = String`/`TrustedHtml` on SSR.)
- `<Link href="/about">` lowers to `<a href="/about">` plus a direct click
listener that performs client navigation. Its children are rendered inside the
anchor normally.
- `use_params()`, `use_query()`, `navigate()` are ordinary function calls
  compiled as-is; their definitions live in the router module (`solarix::router`
  on the client, absent on native).
- User declarations named `RouteProps`/`LinkProps` or stub functions named
  `Router`/`Route`/`Link` are not called by generated code.

The compiler validates:
- `path` and `href` are static string literals (not expressions).
- `page` is a non-markup expression; Rust name resolution and types are
  checked by `rustc`.
- Duplicate `path` values within one `<Router>` are rejected.
- `*` may only appear as the last `<Route>` child.
- `scroll` is `true`, `false`, or a non-markup boolean expression; `rustc`
  enforces the `bool` type through the typed route table.
- `guard` is a non-markup function path; `rustc` enforces the
  `fn() -> Option<&'static str>` signature through the typed route table.
- Redirect targets are not resolved by the compiler. The runtime re-matches
  each target; a target that matches no declared route leaves the range empty.

## 9. Development server

The dev server (`solarix dev`) must add SPA fallback:

- `GET /`, `GET /index.html`, `GET /__solarix/*`, and existing files under
  `public/` are served as today.
- Any other GET path (e.g. `/about`, `/post/42`) serves the active
  generation's `index.html` shell so the client router can take over.
- `GET` paths matching static assets under `public/` are served as files
  (existing behavior preserved).

This ensures direct URL loads and refreshes work during development.

## 10. Tests required

- Route matching: static, parameter (`:id`), composed paths
  (`/post/:id/comments/:cid`), fallback (`*`), declaration order.
- `use_params()` returns captured parameters; empty map when none.
- `use_query()` parses query string; empty map when none.
- `<Link>` click intercepts, calls `pushState`, navigates; non-intercepted
  anchors unaffected.
- `navigate()` programmatic navigation triggers page swap.
- `popstate` (back/forward) triggers navigation.
- Page replacement disposes old page effects/listeners; new page mounts fresh;
  no state survives between routes.
- Scroll restoration: off by default; `scroll={true}` saves/restores `scrollY`
  by path; back/forward restores saved scroll.
- Route guard: `None` allows navigation; `Some("/login")` redirects to that
  declared route; guard runs before mount.
- SSR renders only the route matching the request path.
- Hydration adopts the server-rendered page nodes (no duplicate DOM).
- Dev server SPA fallback serves `index.html` for non-asset paths.
- Compile-fail: dynamic `path`, dynamic `href`, duplicate paths, `*` not last,
  invalid `guard` signature.
- No `Send`/`Sync` promise; single-threaded reactivity preserved.

## 11. Gaps resolved during implementation

The gaps below were implementation decisions, not contract changes. They are
recorded here so the implementation and the normative sections above stay
consistent.

| Gap | Resolution |
|-----|------------|
| SSR entry point | The scaffold `src/server.rs` exposes `serve_route(render: fn(&str) -> String)`, which calls `solarix_cli::run_ssr_server`. The scaffold `src/bin/solarix-ssr.rs` defines `render_path(path)` with `solarix_ssr::with_router_path(path, \|\| solarix_ssr::into_html(App()))`. `SOLARIX_SSR_RENDER=1` renders once for static prerendering, using `/` or `SOLARIX_SSR_PATH`; otherwise the SSR child serves HTTP and renders the path of each request. |
| `RouteProps` type and compiler lowering | `<Router>`, `<Route>`, and `<Link>` are native reserved component names. The compiler validates them statically and lowers them directly to the runtime (`solarix_dom::router::Route` + `render_router` on the client, `solarix_ssr::Route` + `render_router` on SSR, and an `<a href>` with a direct listener for `<Link>`). User `RouteProps`/`LinkProps` declarations and stub `Router`/`Route`/`Link` functions are not called. Pages may return `DomNode` on the client and `String` or `TrustedHtml` on SSR; generated SSR fragments use `finish_html` to infer the component's return type, and route pages use `into_trusted_html`. |
| Route range and hydration markers | `<Router>` emits a dynamic range using the existing `rsN`/`reN` markers in sequential depth-first slot order, shared by client and SSR. The client hydrates the matched page into the existing range, validating marker identity/order and adopting server nodes through the existing hydration transaction. |
| Router state storage | Client state lives in `crates/solarix-dom/src/router.rs`, re-exported as `solarix::router` (WASM facade and prelude). It uses a `thread_local!` `RefCell<Option<RouterState>>` with signal-backed location snapshots, captured params/query, saved scroll offsets, and a cleanup token. Route matching and query parsing are shared in `crates/solarix-ssr/src/router.rs`, compiled for both SSR and WASM. |
| Link click handler | `<Link>` renders `<a href="...">` and registers a direct DOM `click` listener through the existing listener/owner-scope mechanism. `handle_link_click` ignores non-left clicks and Ctrl/Cmd/Shift/Alt clicks, calls `prevent_default`, pushes history, and swaps the route. External and non-`/` hrefs are left to the browser. Disposal removes the exact listener. |
| Dev and production fallback route | `serve_http` serves the active generation document for `/`, `/index.html`, and route-like paths; with an SSR child it proxies the request path so SSR renders the matched route, otherwise it serves the active shell. `is_route_path` rejects traversal, `/__solarix/*`, dotted asset filenames, `Cargo.toml`, `Cargo.lock`, and `solarix-ssr`. The SSR child applies the same route-path fallback for both development and production so direct loads and refreshes reach the router. |
| Guards | Guards are invoked once, synchronously and untracked (`untracked(guard)`) before mounting a page. `Some(path)` cancels the current navigation and re-matches the redirect target; redirect loops are bounded by the shared redirect limit, after which the range is empty. A wrong guard signature is rejected by `rustc` through the typed route table (`Option<fn() -> Option<&'static str>>`). |
| Scroll restoration | `scroll={true}` saves `window.scrollY` by pathname when leaving the route and restores it after the new page mounts, including on `popstate`. Restoration is skipped during hydration and never participates in SSR. The default is `scroll={false}` with no reads or writes. |
