# Solarix v0.2.0 — Draft release notes

**Status:** approved development contract and implementation plan; not released.

## Goal

Make a Solarix application start a complete local development workflow with
`cargo run`: `.rsx` compilation, native SSR, WASM assets, a local HTTP server,
watching, browser diagnostics, reload, and root-scoped hot replacement.

## Contract additions

- exactly one new host-only package, `solarix-cli`, contains the scaffold,
  supervisor, HTTP server, watcher, protocol, overlay, reload, and HMR;
- `solarix new` creates a one-package consumer application whose normal command
  is `cargo run`;
- `DEV_SERVER_SPEC.md` defines build generations, the health-checked SSR child,
  diagnostic protocol, browser overlay, reload, and HMR lifecycle;
- Failed builds preserve the last known-good generation.
- Development HMR disposes and replaces the root; it does not preserve
  component identity, list identity, signals, memos, props, `Children`, or
  arbitrary state.
- Development endpoints and diagnostics are excluded from production builds.

## Compatibility

The v0.1.0 runtime invariants remain in force. This branch does not add a
Virtual DOM, keyed reconciliation, fragments, implicit state serialization,
or component re-execution as a runtime update strategy.

## Release status

No feature in this document is considered implemented until the v0.2.0 tests,
browser checks, and CI gates pass. All six packages should first be published
as `0.2.0-alpha.1`; the stable release is `0.2.0` after the release checklist
is complete.
