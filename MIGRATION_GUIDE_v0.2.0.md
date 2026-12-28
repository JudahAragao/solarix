# Solarix v0.2.0 — Migration guide

**Status:** draft for the development branch.

## From the v0.1.0 manual workflow

The v0.1.0 consumer workflow invokes `solarix-c` manually, compiles the
generated Rust/WASM output, runs `wasm-bindgen`, and starts a native server
separately. v0.2.0 centralizes those steps in the development process.

The target consumer workflow is:

```bash
cargo install solarix-cli --version 0.2.0-alpha.1 --locked
solarix new minha-app
cd minha-app
cargo run
```

For an existing application, initialize the one-package scaffold with:

```bash
solarix init
cargo run
```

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

## Pending implementation

This guide becomes an upgrade guide only after the v0.2.0 implementation and
release gates are complete. Until then, consumers must use the documented
manual CLI/build workflow from the v0.1.0 examples.
