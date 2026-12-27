# Solarix v0.2.0 — Migration guide

**Status:** draft for the development branch.

## From the v0.1.0 manual workflow

The v0.1.0 consumer workflow invokes `solarix-c` manually, compiles the
generated Rust/WASM output, runs `wasm-bindgen`, and starts a native server
separately. v0.2.0 centralizes those steps in the development process.

The target consumer workflow is:

```bash
cargo run
```

The equivalent standalone command may be exposed as:

```bash
cargo solarix dev
```

## What remains unchanged

- `.rsx` remains constrained Rust plus JSX-like markup;
- `rustc` remains the final Rust compiler;
- client code targets the real DOM through WASM;
- SSR remains native HTML generation;
- effects, listeners, ranges, and components remain owned and disposable;
- there is no Virtual DOM or keyed reconciliation.

## Development behavior

The watcher rebuilds the application after source changes. Successful builds
reload or replace the browser root. Failed builds keep the last known-good
application visible and show diagnostics in the terminal and browser overlay.

Root-level HMR does not preserve arbitrary signals or component identity. State
that must cross a replacement must be explicitly registered through the
development state boundary defined by the implementation; private runtime
introspection is not supported.

## Pending implementation

This guide becomes an upgrade guide only after the v0.2.0 implementation and
release gates are complete. Until then, consumers must use the documented
manual CLI/build workflow from the v0.1.0 examples.
