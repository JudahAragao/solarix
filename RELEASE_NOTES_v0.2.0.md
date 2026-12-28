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

- exactly one new host-only package, `solarix-cli`, contains the scaffold,
  supervisor, HTTP server, watcher, protocol, overlay, reload, and HMR;
- `solarix new` creates a one-package consumer application whose normal command
  is `cargo run`; `solarix init` initializes an existing directory without
  overwriting conflicting files;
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

- `scripts/verify-v020-e2e.sh`: one-package scaffold, `cargo run`, SSR proxy,
  client-only mode, generation assets, first-build error page, failed-build
  preservation, debounced rebuild, WebSocket token/reconnect/order/payloads,
  reload, and root-HMR event classification;
- `scripts/verify-v020-browser-e2e.sh`: real browser mount, listener/range
  interaction, root HMR, old-root/listener/effect disposal, structured
  overlay, active app preservation during a failed build, recovery, and HMR
  failure fallback to full reload;
- `scripts/verify-v020-production.sh`: production WASM dependency and
  development-identifier exclusion;
- `scripts/verify-v020-release.sh`: local package validation and install, plus
  the isolated registry publish/install/consumer flow when
  `SOLARIX_RELEASE_REGISTRY` is configured.

The `0.2.0` release should be tagged only after CI runs these gates and the
isolated-registry job succeeds when a registry is configured.
