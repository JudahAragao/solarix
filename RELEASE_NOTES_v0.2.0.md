# Solarix v0.2.0 — Draft release notes

**Status:** development contract and implementation plan; not released.

## Goal

Make a Solarix application start a complete local development workflow with
`cargo run`: `.rsx` compilation, native SSR, WASM assets, a local HTTP server,
watching, browser diagnostics, reload, and root-scoped hot replacement.

## Contract additions

- `DEV_SERVER_SPEC.md` defines the host process, build generations, watcher,
  diagnostic protocol, browser overlay, reload, and HMR lifecycle.
- Failed builds preserve the last known-good generation.
- Development HMR disposes and replaces the root; it does not promise keyed
  identity or automatic preservation of arbitrary signals.
- Development endpoints and diagnostics are excluded from production builds.

## Compatibility

The v0.1.0 runtime invariants remain in force. This branch does not add a
Virtual DOM, keyed reconciliation, fragments, implicit state serialization,
or component re-execution as a runtime update strategy.

## Release status

No feature in this document is considered implemented until the v0.2.0 tests,
browser checks, and CI gates pass. The first publication should be
`0.2.0-alpha.1`; the stable release is `0.2.0` after the release checklist is
complete.
