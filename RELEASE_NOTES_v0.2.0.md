# Solarix v0.2.0 — Release notes

**Status:** v0.2.0 development workflow implemented and exercised by the
repository acceptance gates. The six packages use the coordinated `0.2.0`
version; publication and tagging are separate release steps after the gates
pass in CI.

## Goal

Make a Solarix application start a complete local development workflow with
`cargo run`: `.rsx` compilation, native SSR, WASM assets, a local HTTP server,
watching, browser diagnostics, reload, and root-scoped hot replacement.

## Contract additions

- exactly one new host-only package, `cargo-solarix`, contains the scaffold,
  supervisor, HTTP server, watcher, protocol, overlay, reload, and HMR;
- `solarix new` creates a one-package consumer application whose normal command
  is `cargo run`; `solarix init` initializes an existing directory without
  overwriting conflicting files;
- the document shell is a clean root `index.html` with no development code;
  the development server injects its bootstrap, overlay, and state payload at
  serve time, and `solarix build` resolves the same file for production;
- `solarix build` writes the deployable output to `target/solarix/build/` in
  the mode configured by `solarix.toml [build] mode` (`ssr` by default, which
  ships the production `solarix-ssr` binary; `static`, which prerenders the
  document and ships no binary);
- a client-side router (`ROUTER_SPEC.md`) provides native `<Router>`,
  `<Route path="/">`, `<Link href="/">`, `use_params()`, `use_query()`, and
  `navigate()` in `.rsx`. SSR renders the route matching the request path;
  the client hydrates and takes over. Page swaps dispose the previous page
  scope and mount the new one; no page state survives a route change.
- `DEV_SERVER_SPEC.md` defines build generations, the health-checked SSR child,
  diagnostic protocol, browser overlay, reload, and HMR lifecycle;
- failed builds preserve the last known-good generation and publish no partial
  generation directory;
- development HMR calls `dispose`, `unmount`, loads the next generation, and
  mounts the new root; it does not preserve component identity, list identity,
  signals, memos, props, `Children`, or arbitrary state;
- development endpoints and diagnostics are excluded from production builds.

## Compatibility

The v0.1.0 runtime invariants remain in force. This branch does not add a
Virtual DOM, keyed reconciliation, fragments, implicit state serialization,
or component re-execution as a runtime update strategy. All six workspace
packages use the synchronized `0.2.0` version.

## Verification

The repository gates cover:

- `scripts/verify-v030-e2e.sh`: one-package scaffold, `cargo run`, SSR proxy,
  client-only mode, generation assets, first-build error page, failed-build
  preservation, debounced rebuild, WebSocket token/reconnect/order/payloads,
  reload, and root-HMR event classification;
- `scripts/verify-v030-browser-e2e.sh`: real browser mount, listener/range
  interaction, root HMR, old-root/listener/effect disposal, structured
  overlay, active app preservation during a failed build, recovery, and HMR
  failure fallback to full reload;
- `scripts/verify-v030-production.sh`: production WASM dependency and
  development-identifier exclusion;
- `scripts/verify-v030-release.sh`: local package validation and install, plus
  a `cargo publish --dry-run` publication rehearsal for every package whose
  workspace dependencies exist on crates.io (all six after those dependency
  versions are published);
- `scripts/verify-v030-build.sh`: `solarix build` output structure, absence of
  development material in the output, production SSR binary serving (shell,
  assets, MIME types, traversal/source/binary rejection), and a real browser
  hydrating the prerendered static export (SSR markers adopted, client
  generation attached, listeners interactive);
- `scripts/verify-v030-router.sh`: route matching (static, `:param`, `*`),
  parameter capture via `use_params()`, query string via `use_query()`,
  `<Link>` navigation with `pushState` and no full reload, `popstate`
  back/forward, scroll restoration, client guards, page replacement disposal,
  SSR route rendering, hydration parity, and development server SPA fallback.

The `0.2.0` release should be tagged only after CI runs these gates. The real
`cargo publish` to crates.io stays a manual, sequential step after tagging.
