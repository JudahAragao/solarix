# Solarix v0.2.0 — Migration guide

**Status:** development contract; upgrade guidance applies to the v0.2.0 workflow.

## From the v0.1.0 manual workflow

The v0.1.0 consumer workflow invokes `solarix-c` manually, compiles the
generated Rust/WASM output, runs `wasm-bindgen`, and starts a native server
separately. v0.2.0 centralizes those steps in the development process.

The target consumer workflow is:

```bash
cargo install cargo-solarix --version 0.2.0 --locked
solarix new my-app
cd my-app
cargo run
```

For an existing application, initialize the one-package scaffold with:

```bash
solarix init
cargo run
```

## The document shell moves to the project root

Early v0.2.0 scaffolds placed the shell at `public/index.html` and inlined the
development bootstrap, overlay, and state payload in that file. The shell now
lives at the project root as `index.html` and contains no development code:
`solarix dev` injects the development block when serving the page, and
`solarix build` resolves the same file for production.

To migrate an existing scaffolded application:

```bash
git mv public/index.html index.html
```

Remove any inlined development `<style>`/`<script>` block (overlay,
`WebSocket`, `__SOLARIX_*` development tokens) from the moved file; the
injected block replaces it. Keep `public/` for static assets only — files
there are copied verbatim into builds.

## Scaffold version and stale includes

v0.2.0 scaffolds write `.solarix/scaffold-version` and use the multi-file
generated layout:

- `include!("generated/client/mod.rs")` in `src/client.rs`;
- `include!("../generated/ssr/mod.rs")` in `src/bin/solarix-ssr.rs`.

Old v0.2.0 drafts and v0.1.0 manual scaffolds used
`include!("generated/app_client.rs")` and
`include!("../generated/app_ssr.rs")`. `solarix dev` and `solarix build`
reject a missing or mismatched `.solarix/scaffold-version` marker or a legacy
include path with diagnostic `E-SCAFFOLD-STALE`; update the include paths as
shown above or regenerate the scaffold in a clean directory with `solarix new`
(or update matching files with `solarix init`).

## Production builds

```bash
solarix build
```

writes the deployable application to `target/solarix/build/`. The mode comes
from `solarix.toml`:

```toml
[build]
mode = "ssr" # default: resolved shell + assets + production solarix-ssr binary
# mode = "static"  # prerendered document, no server binary
```

A shell that still contains development tokens fails the build with an
actionable diagnostic instead of shipping development code.

## Client-side router

v0.2.0 includes a client-side router specified in `ROUTER_SPEC.md`. Declare
routes natively in `.rsx`:

```rust
<Router>
    <Route path="/" page={Home} />
    <Route path="/about" page={About} />
    <Route path="/post/:id" page={Post} />
    <Route path="*" page={NotFound} />
</Router>
```

Read captured parameters and query string inside page components:

```rust
let params = use_params(); // {"id": "42"} for /post/42
let query = use_query();   // {"a": "1"} for /?a=1
navigate("/about");        // programmatic navigation
```

Navigate with `<Link href="/about">`. Page swaps dispose the previous page
scope and mount the new one; no page state survives a route change.

## What remains unchanged

- `.rsx` remains constrained Rust plus JSX-like markup;
- `rustc` remains the final Rust compiler;
- client code targets the real DOM through WASM;
- SSR remains native HTML generation;
- effects, listeners, ranges, and components remain owned and disposable;
- there is no Virtual DOM or keyed reconciliation.

## Development behavior

The watcher rebuilds the application after source changes. Successful client
builds replace the browser root without page navigation. SSR or document-shell
changes use a full reload after the new native SSR child is healthy. Failed
builds keep the last known-good application visible and show diagnostics in the
terminal and browser overlay.

Root-level HMR does not preserve arbitrary signals or component identity. State
is not preserved in v0.2.0: signals, memos, props, `Children`, list identity,
and component identity are all recreated. Private runtime introspection and
automatic HMR state serialization are not supported.

## Verification status

The v0.2.0 development workflow is implemented in the six packages at
`0.2.0`. The repository gates exercise the scaffold, `cargo run`
startup, SSR/WASM generation, atomic publication, WebSocket protocol,
diagnostics overlay, root HMR, production exclusion, package/install flow,
the `solarix build` production output including browser hydration of the
static export, and the client-side router gate (route matching, params,
query, `<Link>`/pushState, `popstate`, scroll, guards, disposal, SSR route
rendering, hydration parity, and development SPA fallback).
Consumers who need the released v0.1.0 runtime contract can continue using the
manual `solarix-c` workflow from the v0.1.0 examples.
