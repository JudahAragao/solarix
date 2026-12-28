# Solarix v0.2.0 — Migration guide

**Status:** development contract; upgrade guidance applies to the v0.2.0 workflow.

## From the v0.1.0 manual workflow

The v0.1.0 consumer workflow invokes `solarix-c` manually, compiles the
generated Rust/WASM output, runs `wasm-bindgen`, and starts a native server
separately. v0.2.0 centralizes those steps in the development process.

The target consumer workflow is:

```bash
cargo install solarix-cli --version 0.2.0 --locked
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

## Verification status

The v0.2.0 development workflow is implemented in the six packages at
`0.2.0`. The repository gates exercise the scaffold, `cargo run`
startup, SSR/WASM generation, atomic publication, WebSocket protocol,
diagnostics overlay, root HMR, production exclusion, and package/install flow.
Consumers who need the released v0.1.0 runtime contract can continue using the
manual `solarix-c` workflow from the v0.1.0 examples.
