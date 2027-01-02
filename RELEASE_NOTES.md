# Solarix v0.3.0

See `RELEASE_NOTES_v0.3.0.md` for the current release. Notes below are historical.

---

# Solarix v0.1.0

## Implemented

- `.rsx` to `.rs` compilation for the documented client and SSR subset.
- Fine-grained signals, effects, memos, batching, disposal and owner scopes.
- Real DOM templates, direct listeners, typed control properties and stable ranges.
- Native SSR escaping, versioned state envelopes and deterministic hydration markers.
- Strict hydration of roots, components, children and non-keyed dynamic ranges.
- Executable counter, todo-list, form and Axum SSR/hydration examples.
- Native, WASM, browser and CI validation gates.

## Deliberate v0.1.0 limitations

- No Virtual DOM, fragments, multiple component roots or keyed reconciliation.
- Lists replace their complete range; item identity is not preserved.
- State serialization is explicit through `StateCollector`.
- Hydration is strict and does not silently remount or repair mismatched trees.
- DOM property support is limited to the documented typed mapping; unsupported
  properties return an explicit error.
- Streaming SSR, Suspense, routing, global state, workers and `Send`/`Sync`
  guarantees are outside this contract.
- Native release uses `panic = "unwind"` so RAII cleanup is testable. The
  `wasm32-unknown-unknown` browser target cannot recover arbitrary Rust panics;
  recoverable DOM/range/hydration construction failures therefore return
  `Result`/`JsValue` and are tested as error paths.

## Validation

The release gate consists of formatting, native tests, native and WASM checks,
Clippy, generated example compilation, and headless Chrome tests. A release
must also run `.github/workflows/ci.yml` successfully on the remote CI service.

## v0.2.0 development contract

The `feature/v0.2.0-dev-server` branch defines the next development workflow
in `DEV_SERVER_SPEC.md`. Its implementation is not part of the v0.1.0 release.
The target workflow adds exactly one host-only package, `cargo-solarix`, and a
one-package scaffold with `solarix new` followed by `cargo run`. It includes
automatic `.rsx`/Rust/WASM builds, native SSR, a health-checked SSR child,
local HTTP serving, file watching, structured diagnostics with a browser
overlay, the `solarix-dev/v1` WebSocket protocol, full reload, and root-scoped
hot replacement with deterministic disposal. No v0.2.0 feature should be
described as implemented until its corresponding tests pass.
